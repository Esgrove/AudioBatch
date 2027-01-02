# /// script
# requires-python = ">=3.11"
# dependencies = ["mutagen>=1.48.1", "psutil"]
# ///
"""
Executable-level CLI contracts shared by both implementations.

Run with uv run --script tests/cli_integration.py --cli /absolute/path/to/cli.
Each case uses copied fixtures and an explicit application-storage root.
No invocation normalizes committed fixtures or uses the system trash.
"""

from __future__ import annotations

import argparse
import base64
import contextlib
import csv
import io
import json
import math
import os
import shutil
import signal
import sqlite3
import stat
import string
import struct
import subprocess
import sys
import tempfile
import threading
import time
import unicodedata
import unittest
import wave
from contextlib import closing
from decimal import Decimal
from pathlib import Path
from typing import Any, ClassVar
from unittest.mock import patch
from xml.sax.saxutils import quoteattr

import psutil
from mutagen.aiff import AIFF

if sys.platform == "win32":
    import _winapi
    import winreg

FIXTURES = Path(__file__).resolve().parents[1] / "fixtures"
TONE = "sine_stereo_44100_16.wav"
TIMEOUT_SECONDS = 30
ID3_COMPRESSION_FLAG = 0x08
INTERRUPTED_EXIT_CODE = 130
# A folder of this length holds files whose path is longer than the 260 characters of the classic Windows limit.
LONG_PATH_FOLDER_LENGTH = 235
PLUGIN_SCAN_COPIES = 6
# Invocations that only print, so they need no application storage.
STORAGE_FREE_COMMANDS = (("--help",), ("--version",), ("list", "--help"), ("completion", "bash"))
# serde_json writes a number without an exponent when its decimal point falls in this range.
SERDE_PLAIN_MAXIMUM_EXPONENT = 16
SERDE_PLAIN_MINIMUM_EXPONENT = -5
FIELDS = [
    "path",
    "name",
    "format",
    "sampleRate",
    "channels",
    "bitsPerSample",
    "durationSeconds",
    "peakDbfs",
    "truePeakDbtp",
    "integratedLufs",
    "maxShortTermLufs",
    "plrDb",
    "psrDb",
    "crestFactorDb",
    "dcOffsets",
    "clipCounts",
    "clipsTotal",
    "stereoCorrelation",
    "status",
    "error",
]


def serde_number(value: float) -> str:
    """Write a float as serde_json does: shortest round-trip digits, with an exponent below 1e-5 or from 1e+16."""
    sign = "-" if math.copysign(1.0, value) < 0 else ""
    if value == 0:
        return f"{sign}0.0"
    # repr gives the shortest digits that read back to the same double, as serde_json's ryu does.
    exact = Decimal(repr(abs(value))).normalize().as_tuple()
    significant = "".join(str(digit) for digit in exact.digits)
    length = len(significant)
    point = length + int(exact.exponent)
    if length <= point <= SERDE_PLAIN_MAXIMUM_EXPONENT:
        return f"{sign}{significant}{'0' * (point - length)}.0"
    if 0 < point <= SERDE_PLAIN_MAXIMUM_EXPONENT:
        return f"{sign}{significant[:point]}.{significant[point:]}"
    if SERDE_PLAIN_MINIMUM_EXPONENT < point <= 0:
        return f"{sign}0.{'0' * -point}{significant}"
    fraction = f".{significant[1:]}" if length > 1 else ""
    exponent_sign = "+" if point > 0 else ""
    return f"{sign}{significant[0]}{fraction}e{exponent_sign}{point - 1}"


def serde_json_text(value: object, level: int = 0) -> str:
    """Render parsed JSON as serde_json's pretty writer does, with two spaces of indentation."""
    indent = "  " * (level + 1)
    closing_indent = "  " * level
    if isinstance(value, dict):
        if not value:
            return "{}"
        items = ",\n".join(
            f"{indent}{json.dumps(key, ensure_ascii=False)}: {serde_json_text(item, level + 1)}"
            for key, item in value.items()
        )
        return f"{{\n{items}\n{closing_indent}}}"
    if isinstance(value, list):
        if not value:
            return "[]"
        items = ",\n".join(f"{indent}{serde_json_text(item, level + 1)}" for item in value)
        return f"[\n{items}\n{closing_indent}]"
    if isinstance(value, float):
        return serde_number(value)
    return json.dumps(value, ensure_ascii=False)


def long_paths_enabled() -> bool:
    """Return whether programs that support long paths can use them, which Windows leaves to a system setting."""
    if sys.platform != "win32":
        return True
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\FileSystem") as key:
            return winreg.QueryValueEx(key, "LongPathsEnabled")[0] == 1
    except OSError:
        return False


def aiff_chunks(data: bytes) -> list[tuple[bytes, bytes]]:
    """Split an AIFF file into the ids and bodies of its chunks, and require its sizes to cover the whole file."""
    assert data[:4] == b"FORM"
    assert data[8:12] == b"AIFF"
    assert struct.unpack(">I", data[4:8])[0] == len(data) - 8
    chunks = []
    position = 12
    while position < len(data):
        identifier, size = struct.unpack(">4sI", data[position : position + 8])
        chunks.append((identifier, data[position + 8 : position + 8 + size]))
        position += 8 + size + size % 2
    assert position == len(data)
    return chunks


def write_aiff(path: Path, chunks: list[tuple[bytes, bytes]]) -> None:
    """Write an AIFF file from the ids and bodies of its chunks."""
    body = b"".join(
        identifier + struct.pack(">I", len(contents)) + contents + b"\0" * (len(contents) % 2)
        for identifier, contents in chunks
    )
    path.write_bytes(b"FORM" + struct.pack(">I", len(body) + 4) + b"AIFF" + body)


class CliIntegration(unittest.TestCase):
    """Test process boundaries without duplicating the numerical parity matrix."""

    executable: ClassVar[Path]
    artifacts: ClassVar[Path | None] = None
    test_plugin: ClassVar[Path | None] = None

    def setUp(self) -> None:
        """Create isolated audio, working-directory, and persistent-storage trees."""
        temporary = tempfile.TemporaryDirectory(prefix="audiobatch-cli-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.audio = self.root / "Ääni ja kuva"
        self.audio.mkdir()
        self.storage = self.root / "storage"
        self.database = self.storage / "AudioBatch" / "analysis.db"
        self.invocations: list[dict[str, object]] = []
        self.addCleanup(self.save_failure_artifacts)

    def save_failure_artifacts(self) -> None:
        """Retain command diagnostics when unittest records a case failure."""
        # unittest keeps the running outcome in a private attribute without a public accessor.
        outcome = getattr(self, "_outcome", None)
        if self.artifacts is None or outcome is None or outcome.result is None:
            return
        result = outcome.result
        if not any(
            test is self or getattr(test, "test_case", None) is self for test, _ in [*result.failures, *result.errors]
        ):
            return
        destination = self.artifacts / self._testMethodName
        destination.mkdir(parents=True, exist_ok=True)
        (destination / "commands.json").write_text(
            json.dumps(self.invocations, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        if self.storage.exists():
            shutil.copytree(self.storage, destination / "storage", dirs_exist_ok=True)

    def copy_fixture(self, name: str = TONE, destination: str | None = None) -> Path:
        """Copy a committed fixture under this case's disposable audio directory."""
        output = self.audio / (destination or name)
        output.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(FIXTURES / name, output)
        return output

    def environment(self, data_root: str | None = None, delete: str = "0") -> dict[str, str]:
        """Return the variables of a child process with isolated storage and plain output."""
        environment = os.environ.copy()
        environment.update(
            AUDIOBATCH_DATA_ROOT=str(self.storage) if data_root is None else data_root,
            AUDIOBATCH_DELETE=delete,
            NO_COLOR="1",
            CLICOLOR="0",
            CLICOLOR_FORCE="0",
            TERM="dumb",
        )
        return environment

    def invoke(
        self,
        *arguments: str | Path,
        expected: int = 0,
        cwd: Path | None = None,
        data_root: str | None = None,
        delete: str = "0",
    ) -> subprocess.CompletedProcess[str]:
        """Run a bounded child with isolated storage and capture both streams separately."""
        command = [str(self.executable), *(str(argument) for argument in arguments)]
        entry: dict[str, object] = {"command": command, "cwd": str(cwd or self.audio)}
        self.invocations.append(entry)
        try:
            result = subprocess.run(  # noqa: S603
                command,
                cwd=cwd or self.audio,
                env=self.environment(data_root, delete),
                capture_output=True,
                encoding="utf-8",
                errors="strict",
                timeout=TIMEOUT_SECONDS,
                check=False,
            )
        except subprocess.TimeoutExpired as error:
            entry.update(timeout=True, stdout=str(error.stdout), stderr=str(error.stderr))
            self.fail(f"Process timed out: {command!r}\n{error}")
        entry.update(exit_code=result.returncode, stdout=result.stdout, stderr=result.stderr)
        assert result.returncode == expected, json.dumps(entry, ensure_ascii=False, indent=2)
        assert "\x1b[" not in result.stdout, "Machine-readable/nonterminal output must not contain ANSI escapes"
        return result

    def analyze(self, *paths: str | Path, refresh: bool = False, expected: int = 0) -> list[dict[str, Any]]:
        """Parse the actual executable's complete JSON stream, rejecting stray diagnostics."""
        arguments = ["--output", "json", "--jobs", "1", "--sort", "name"]
        if refresh:
            arguments.append("--refresh")
        result = self.invoke(*arguments, *paths, expected=expected)
        records = json.loads(result.stdout)
        assert isinstance(records, list)
        assert self.database.is_file(), "The CLI must be rebuilt with AUDIOBATCH_DATA_ROOT support before testing"
        for record in records:
            assert set(record) == set(FIELDS)
        return records

    def database_row(self, path: Path) -> dict[str, object]:
        """Read persistent identity and measurement state after a child has exited."""
        assert self.database.is_file(), f"Missing isolated database: {self.database}"
        with closing(sqlite3.connect(self.database)) as connection, connection:
            connection.row_factory = sqlite3.Row
            row = connection.execute("SELECT * FROM file_analysis WHERE file_path = ?", (str(path),)).fetchone()
        assert row is not None, f"No cached result for {path}"
        return dict(row)

    def mark_cache_timestamp(self, path: Path) -> None:
        """Set a persistence sentinel without changing source identity or measured values."""
        with closing(sqlite3.connect(self.database)) as connection, connection:
            connection.execute("UPDATE file_analysis SET updated_at_ms = 1 WHERE file_path = ?", (str(path),))

    def plugin_preset(
        self, gain: float = 0.5, width: float = 0.5, latency: int = 256, *, named: bool = False
    ) -> Path | str:
        """Write each host's native preset independently for the repository's known test effect, without conversion."""
        build = FIXTURES.parent / "build"
        candidates = [
            self.test_plugin,
            Path(os.environ["AUDIOBATCH_TEST_VST3"]) if "AUDIOBATCH_TEST_VST3" in os.environ else None,
            build
            / "test-plugin-release/test-plugin/AudioBatchTestPlugin_artefacts/Release/VST3/AudioBatch Test MS.vst3",
            build / "test-plugin-debug/test-plugin/AudioBatchTestPlugin_artefacts/Debug/VST3/AudioBatch Test MS.vst3",
            build
            / "app-debug/audiobatch/test-plugin/AudioBatchTestPlugin_artefacts/Debug/VST3/AudioBatch Test MS.vst3",
        ]
        bundle = next((candidate.resolve() for candidate in candidates if candidate and candidate.is_dir()), None)
        assert bundle is not None, "Build AudioBatch Test MS or set AUDIOBATCH_TEST_VST3 before CLI contracts"

        # JUCE's public XML-in-binary plugin state envelope. The component accepts this without private wrapper data.
        def binary_xml(text: str) -> bytes:
            """Encode the test plugin's documented parameter tree in JUCE's little-endian state envelope."""
            encoded = text.encode("utf-8")
            return struct.pack("<II", 0x21324356, len(encoded)) + encoded + b"\0"

        component = binary_xml(
            f'<AudioBatchTestMS><PARAM id="gain" value="{gain}"/><PARAM id="width" value="{width}"/>'
            f'<PARAM id="latency" value="{latency}"/></AudioBatchTestMS>'
        )
        rust = self.executable.name.startswith("audiobatch-rs")
        name = "CLI Test MS"
        if rust:
            folder = self.storage / "AudioBatch-rs/chain-presets"
            path = folder / f"{name}.json" if named else self.root / "preset.json"
            preset = {
                "name": name,
                "version": 1,
                "slots": [
                    {
                        "plugin": {
                            "name": "AudioBatch Test MS",
                            "class_id": "ABCDEF019182FAEB4162747341626D73",
                            "bundle": str(bundle),
                        },
                        "enabled": True,
                        "component_state": base64.b64encode(component).decode(),
                        "controller_state": "",
                    }
                ],
            }
            text = json.dumps(preset)
        else:
            # JUCE's host envelope uses its historical little-endian six-bit memory-block encoding internally.
            alphabet = "." + string.ascii_uppercase + string.ascii_lowercase + string.digits + "+"
            bits = int.from_bytes(component, "little")
            packed = f"{len(component)}." + "".join(
                alphabet[(bits >> shift) & 63] for shift in range(0, len(component) * 8, 6)
            )
            state = base64.b64encode(
                binary_xml(f"<VST3PluginState><IComponent>{packed}</IComponent></VST3PluginState>")
            ).decode()
            unique_id = 0
            for word in (0xABCDEF01, 0x9182FAEB, 0x41627473, 0x41626D73):
                unique_id = (unique_id * 31 + word) & 0xFFFFFFFF
            folder = self.storage / "AudioBatch/settings/Chain Presets"
            path = folder / f"{name}.xml" if named else self.root / "preset.xml"
            text = (
                f'<PLUGIN_CHAIN_PRESET name="{name}" version="1"><PLUGIN_CHAIN><SLOT enabled="1" state="{state}">'
                f'<PLUGIN name="AudioBatch Test MS" format="VST3" file={quoteattr(str(bundle))} '
                f'uniqueId="{unique_id:x}" '
                'numInputs="2" numOutputs="2"/></SLOT></PLUGIN_CHAIN></PLUGIN_CHAIN_PRESET>'
            )
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return name if named else path

    def test_nonfinite_pcm_fails_cleanly_and_reuses_cached_failure(self) -> None:
        """NaN and both infinities in either channel must never publish successful metrics or rendered audio."""
        for label, value in [("nan", float("nan")), ("positive-inf", float("inf")), ("negative-inf", -float("inf"))]:
            for channel in range(2):
                with self.subTest(value=label, channel=channel):
                    source = self.audio / f"{label}-{channel}.wav"
                    samples = [0.25, -0.25] * 4410
                    samples[20 + channel] = value
                    payload = struct.pack(f"<{len(samples)}f", *samples)
                    source.write_bytes(
                        struct.pack(
                            "<4sI4s4sIHHIIHH4sI",
                            b"RIFF",
                            len(payload) + 36,
                            b"WAVE",
                            b"fmt ",
                            16,
                            3,
                            2,
                            44_100,
                            44_100 * 8,
                            8,
                            32,
                            b"data",
                            len(payload),
                        )
                        + payload
                    )
                    original = source.read_bytes()
                    first = self.analyze(source, expected=2)[0]
                    assert first["status"] == "failed"
                    assert "Non-finite" in first["error"]
                    assert "NaN" not in json.dumps(first)
                    assert "Infinity" not in json.dumps(first)
                    self.mark_cache_timestamp(source)
                    cached = self.analyze(source, expected=2)[0]
                    assert cached["status"] == "failed"
                    assert self.database_row(source)["updated_at_ms"] == 1
                    for output_format in ["json", "csv", "table"]:
                        result = self.invoke("-nFD", "-o", output_format, source, expected=2)
                        assert "Non-finite" in result.stderr
                        assert source.read_bytes() == original
                        assert not source.with_suffix(".aif").exists()

    def test_process_matches_independent_plugin_outputs(self) -> None:
        """Actual executable rendering restores native preset state, folds mono, and compensates latency exactly."""
        cases = [
            ("stereo_split_44100_16.wav", 0.5, 0.5, 0, "ms_gain_0.5_width_0.5_stereo_split_44100_16.wav"),
            ("stereo_split_44100_16.wav", 1, 0, 0, "ms_gain_1_width_0_stereo_split_44100_16.wav"),
            ("stereo_split_44100_16.wav", 1, 2, 0, "ms_gain_1_width_2_stereo_split_44100_16.wav"),
            ("sine_mono_44100_16.wav", 0.5, 1, 0, "ms_gain_0.5_width_1_sine_mono_44100_16.wav"),
            ("stereo_split_44100_16.wav", 0.5, 0.5, 256, "ms_gain_0.5_width_0.5_latency_256_stereo_split_44100_16.wav"),
        ]
        for index, (fixture, gain, width, latency, expected) in enumerate(cases):
            with self.subTest(expected=expected):
                source = self.copy_fixture(fixture, f"case{index}.wav")
                preset = self.plugin_preset(gain, width, latency, named=index == 0)
                result = self.invoke(
                    "process", "--preset", preset, "--delete", "--jobs", "2", "--output", "json", source
                )
                records = json.loads(result.stdout)
                assert len(records) == 1, result.stdout
                assert records[0]["status"] == "analyzed", result.stdout
                output = source.with_suffix(".aif")
                assert records[0]["path"] == str(output)
                assert not source.exists()
                data = output.read_bytes()
                position = data.index(b"SSND")
                size = struct.unpack_from(">I", data, position + 4)[0]
                offset = struct.unpack_from(">I", data, position + 8)[0]
                samples = data[position + 16 + offset : position + 8 + size]
                with wave.open(str(FIXTURES / "plugin_expected" / expected), "rb") as reader:
                    expected_pcm = reader.readframes(reader.getnframes())
                swapped = bytearray(samples)
                swapped[0::2], swapped[1::2] = samples[1::2], samples[0::2]
                assert swapped == expected_pcm, "Rendered PCM must match the independent plugin oracle exactly"
                self.database_row(output)
                fresh = self.analyze(output, refresh=True)[0]
                assert fresh | {"status": records[0]["status"]} == records[0]

    def test_process_recurse_prechain_gain_and_conflicts(self) -> None:
        """Recurse/jobs reach the common discovery service and normalization runs before, never after, the chain."""
        preset = self.plugin_preset(0.5, 1, 0)
        mono = self.copy_fixture("sine_mono_44100_16.wav", "nested/mono.wav")
        result = self.invoke("process", "-p", preset, "-rDnj2", "--peak", "0", "-o", "json", self.audio)
        rows = json.loads(result.stdout)
        assert len(rows) == 1
        assert rows[0]["peakDbfs"] == -6.02, "Half gain must follow normalization to 0 dBFS"
        assert mono.with_suffix(".aif").exists()
        loudness = self.copy_fixture("sine_mono_44100_16.wav", "loudness.wav")
        result = self.invoke("process", "-p", preset, "-Dn", "--lufs", "-20", "-o", "json", loudness)
        assert abs(json.loads(result.stdout)[0]["integratedLufs"] - (-26.02)) < 0.01
        first = self.copy_fixture(destination="conflict.wav")
        second = self.copy_fixture("sine_stereo_44100_16.flac", "conflict.flac")
        result = self.invoke("process", "-p", preset, "-Dj2", "-o", "json", first, second, expected=2)
        rows = json.loads(result.stdout)
        assert len(rows) == 2
        assert sum(row["status"] == "failed" for row in rows) == 1
        assert "Another selected file" in result.stdout

    def test_process_preserves_source_metadata(self) -> None:
        """Native preset rendering uses the production metadata copier before publishing its AIFF output."""
        preset = self.plugin_preset(0.5, 1, 0)
        source = self.copy_fixture("tagged_stereo_44100_16.flac", "tagged.flac")
        self.invoke("process", "-p", preset, "-D", "-o", "json", source)
        data = source.with_suffix(".aif").read_bytes()
        assert b"ID3 " in data
        for frame, text in [(b"TIT2", b"Test Tone"), (b"TPE1", b"AudioBatch"), (b"TALB", b"Fixtures")]:
            assert frame in data
            assert text in data

    def test_process_custom_gain_refusal_and_mixed_failures(self) -> None:
        """Persisted gain overrides pre-chain normalization, refusal uses unity, and unreadable files stay visible."""
        preset = self.plugin_preset(0.5, 1, 0)
        source = self.copy_fixture("sine_mono_44100_16.wav", "custom.wav")
        self.analyze(source)
        with closing(sqlite3.connect(self.database)) as connection, connection:
            connection.execute(
                "UPDATE file_analysis SET has_custom_gain = 1, custom_gain_db = -6.020599913279624 WHERE file_path = ?",
                (str(source),),
            )
        result = self.invoke("process", "-p", preset, "-Dn", "--peak", "0", "-o", "json", source)
        assert abs(json.loads(result.stdout)[0]["peakDbfs"] - (-18.06)) < 0.01
        silent = self.copy_fixture("silence_stereo_44100_16.wav", "silent.wav")
        broken = self.copy_fixture("broken.wav")
        result = self.invoke("process", "-p", preset, "-Dn", "-o", "json", silent, broken, expected=2)
        rows = json.loads(result.stdout)
        assert len(rows) == 2
        assert sum(row["status"] == "failed" for row in rows) == 1
        assert silent.with_suffix(".aif").exists()
        assert broken.exists()
        assert "Not normalized before the plugins" in result.stderr

    def test_process_rejects_damaged_slots_without_touching_files(self) -> None:
        """Never render a recovered partial chain, even with force and source deletion requested."""
        source = self.copy_fixture("sine_mono_44100_16.wav")
        output = source.with_suffix(".aif")
        output.write_bytes(b"existing output must survive")
        original = source.read_bytes()
        for damage in ["description", "state", "enabled"]:
            with self.subTest(damage=damage):
                preset = Path(self.plugin_preset())
                if preset.suffix == ".json":
                    value = json.loads(preset.read_text())
                    damaged = json.loads(json.dumps(value["slots"][0]))
                    if damage == "description":
                        damaged.pop("plugin")
                    elif damage == "state":
                        damaged["component_state"] = "not base64!"
                    else:
                        damaged["enabled"] = "garbage"
                    value["slots"].append(damaged)
                    preset.write_text(json.dumps(value))
                else:
                    text = preset.read_text()
                    damaged = (
                        '<SLOT enabled="1"/>'
                        if damage == "description"
                        else (text[text.index("<SLOT ") : text.index("</SLOT>") + len("</SLOT>")])
                    )
                    if damage == "state":
                        start = damaged.index('state="') + len('state="')
                        end = damaged.index('"', start)
                        damaged = damaged[:start] + "not base64!" + damaged[end:]
                    elif damage == "enabled":
                        damaged = damaged.replace('enabled="1"', 'enabled="garbage"')
                    preset.write_text(text.replace("</PLUGIN_CHAIN>", damaged + "</PLUGIN_CHAIN>"))
                result = self.invoke("process", "-p", preset, "-FD", "-o", "json", source, expected=1)
                assert "preset" in result.stderr.lower()
                assert source.read_bytes() == original
                assert output.read_bytes() == b"existing output must survive"

    def test_process_validation_and_output_safety(self) -> None:
        """Invalid arguments/presets do not modify sources, and force/delete do not require normalization."""
        source = self.copy_fixture()
        for arguments in [
            ("process",),
            ("process", "--preset", "missing"),
            ("process", "--preset", "missing", "--peak", "-1"),
            ("process", "--preset", "missing", "-n", "--peak", "-1", "--lufs", "-14"),
            ("process", "--preset", "missing", "--jobs", "0"),
        ]:
            self.invoke(*arguments, source, expected=1)
            assert source.exists()
            assert not source.with_suffix(".aif").exists()
        preset = self.plugin_preset(1, 1, 0)
        output = source.with_suffix(".aif")
        output.write_bytes(b"sentinel")
        self.invoke("process", "-p", preset, "-D", "-o", "json", source, expected=2)
        assert source.exists()
        assert output.read_bytes() == b"sentinel"
        result = self.invoke("process", "-p", preset, "-FD", "-o", "csv", source)
        assert next(iter(csv.DictReader(io.StringIO(result.stdout))))["path"] == str(output)
        assert not source.exists()
        self.invoke("process", "-p", preset, "-D", output)
        native = Path(preset)
        native.write_text(
            '{"name":"Empty", "version":1, "slots":[]}'
            if native.suffix == ".json"
            else '<PLUGIN_CHAIN_PRESET version="1"><PLUGIN_CHAIN/></PLUGIN_CHAIN_PRESET>'
        )
        unchanged = output.read_bytes()
        self.invoke("process", "-p", native, "-D", output, expected=1)
        assert output.read_bytes() == unchanged
        native.write_text("not a preset")
        self.invoke("process", "-p", native, "-D", output, expected=1)
        assert output.read_bytes() == unchanged

    def test_help_version_and_usage_streams(self) -> None:
        """Help/version avoid application storage and usage errors leave stdout empty."""
        help_result = self.invoke("--help")
        assert "--normalize" in help_result.stdout
        assert "--output" in help_result.stdout
        assert help_result.stderr == ""
        version = self.invoke("--version")
        assert version.stdout.strip()
        assert version.stderr == ""
        assert not self.storage.exists(), "Help/version must not initialize cache or logging"
        invalid = self.invoke("--definitely-not-an-option", expected=1)
        assert invalid.stdout == ""
        assert "--definitely-not-an-option" in invalid.stderr
        invalid_target = self.invoke("--peak", "-1", expected=1)
        assert invalid_target.stdout == ""
        assert "--normalize" in invalid_target.stderr

    def test_help_and_version_follow_argument_order(self) -> None:
        """An invalid argument before help or version is reported, while later arguments are not checked."""
        for arguments in (["-h", "--jobs", "0"], ["--force", "-h"], ["list", "-h", "--bogus"], ["-V", "--bogus"]):
            with self.subTest(arguments=arguments):
                result = self.invoke(*arguments)
                assert result.stdout.strip()
                assert result.stderr == ""
        assert not self.storage.exists(), "Help and version must not initialize cache or logging"
        for arguments in (["--jobs", "0", "-h"], ["--bogus", "-h"], ["-o", "xml", "-h"], ["list", "-V"]):
            with self.subTest(arguments=arguments):
                result = self.invoke(*arguments, expected=1)
                assert result.stdout == ""

    def test_option_values_and_double_dash(self) -> None:
        """Option values match case-insensitively, and a bare double dash makes later arguments paths."""
        completion = self.invoke("completion", "ZSH")
        assert completion.stdout.strip()
        missing = self.invoke("--", "-x.wav", expected=2)
        assert "-x.wav" in missing.stderr
        rejected = self.invoke("list", "--", "-x", expected=1)
        assert rejected.stdout == ""
        unknown_sort = self.invoke("--sort", "bogus", self.audio, expected=1)
        assert "Sort mode must be one of: peak, lufs, loudness, name, path" in unknown_sort.stderr

    def test_delete_environment_accepts_the_same_boolish_values(self) -> None:
        """Both CLIs accept the same AUDIOBATCH_DELETE values, case-insensitively, and reject the rest."""
        for value in ("y", "T", "yes", "On", "1"):
            with self.subTest(value=value):
                result = self.invoke("--jobs", "1", delete=value, expected=1)
                assert "--delete can only be used with --normalize" in result.stderr
        for value in ("n", "F", "no", "Off", "0"):
            with self.subTest(value=value):
                result = self.invoke("--force", delete=value, expected=1)
                assert "--force can only be used with --normalize" in result.stderr
        for value in ("maybe", "ye", "2"):
            with self.subTest(value=value):
                result = self.invoke("--normalize", delete=value, expected=1)
                assert result.stdout == ""
                assert "delete" in result.stderr.lower()

    def test_invalid_storage_root_fails_closed(self) -> None:
        """An invalid explicit root must not send any writes to normal application storage."""
        source = self.copy_fixture()
        for root in ("relative-storage", "", str(source)):
            with self.subTest(root=root):
                result = self.invoke("--output", "json", source, data_root=root, expected=1)
                assert result.stdout == ""
                assert "AUDIOBATCH_DATA_ROOT" in result.stderr
                assert not (self.audio / "relative-storage").exists()
                assert not self.storage.exists()

    def test_commands_without_storage_ignore_an_invalid_storage_root(self) -> None:
        """Help, version, and completion scripts touch no application storage, so an invalid root does not stop them."""
        valid = {arguments: self.invoke(*arguments).stdout for arguments in STORAGE_FREE_COMMANDS}
        for root in ("relative-storage", ""):
            for arguments, expected in valid.items():
                with self.subTest(root=root, arguments=arguments):
                    result = self.invoke(*arguments, data_root=root)
                    assert result.stdout == expected
                    assert result.stderr == ""
                    assert not (self.audio / "relative-storage").exists()
        assert not self.storage.exists()

    def test_source_metric_fields_and_cache_roundtrip(self) -> None:
        """Both executable front ends expose independent source statistics without gain projections."""
        oracle = json.loads((FIXTURES / "metrics_expected.json").read_text())
        for expected in oracle["fixtures"]:
            with self.subTest(fixture=expected["fixture"]):
                source = self.copy_fixture(expected["fixture"])
                record = self.analyze(source)[0]
                assert record["clipCounts"] == expected["clipCounts"]
                assert record["clipsTotal"] == sum(expected["clipCounts"])
                for field in ("plrDb", "psrDb", "crestFactorDb", "stereoCorrelation"):
                    actual, reference = record[field], expected[field]
                    if reference is None:
                        assert actual is None
                    else:
                        tolerance = 0.006001 if field != "stereoCorrelation" else 0.000000501
                        assert abs(actual - reference) <= tolerance
                assert len(record["dcOffsets"]) == len(expected["dcOffsets"])
                assert all(
                    abs(actual - reference) <= 0.000000501
                    for actual, reference in zip(record["dcOffsets"], expected["dcOffsets"], strict=True)
                )
                row = self.database_row(source)
                assert row["analysis_version"] == 17
                assert (row["stereo_correlation"] is None) == (expected["stereoCorrelation"] is None)
                cached = self.analyze(source)[0]
                assert cached | {"status": record["status"]} == record
                csv_rows = list(csv.DictReader(io.StringIO(self.invoke("--output", "csv", source).stdout)))
                assert json.loads(csv_rows[0]["clipCounts"]) == expected["clipCounts"]
                assert json.loads(csv_rows[0]["dcOffsets"]) == cached["dcOffsets"]

    def test_machine_output_writes_serde_json_text_and_m4a_name(self) -> None:
        """
        Both CLIs write the JSON and CSV text of serde_json, including exponent numbers and the M4A format name.

        The C++ application reads AAC through Core Audio, so it has no M4A support on Windows.
        """
        sources = [self.copy_fixture("stereo_split_44100_16.wav")]
        reads_aac = os.name != "nt" or self.executable.name.startswith("audiobatch-rs")
        if reads_aac:
            sources.append(self.copy_fixture("sine_stereo_44100_aac.m4a"))
        output = self.invoke("--output", "json", *sources).stdout
        records = json.loads(output)
        assert output == serde_json_text(records) + "\n"
        assert any("e-" in serde_number(record["stereoCorrelation"]) for record in records), output
        by_name = {record["name"]: record for record in records}
        if reads_aac:
            assert by_name["sine_stereo_44100_aac.m4a"]["format"] == "M4A file"
        rows = list(csv.DictReader(io.StringIO(self.invoke("--output", "csv", *sources).stdout)))
        for row in rows:
            record = by_name[row["name"]]
            for field in ("durationSeconds", "peakDbfs", "truePeakDbtp", "stereoCorrelation"):
                assert row[field] == serde_number(record[field]), (field, row[field])
            assert row["dcOffsets"] == "[" + ",".join(serde_number(value) for value in record["dcOffsets"]) + "]"

    def test_machine_output_ends_lines_with_line_feeds(self) -> None:
        """Redirected JSON and CSV hold the same bytes on every platform, which text decoding would hide."""
        source = self.copy_fixture()
        for output_format in ("json", "csv"):
            with self.subTest(output_format=output_format):
                result = subprocess.run(  # noqa: S603
                    [str(self.executable), "--output", output_format, str(source)],
                    cwd=self.audio,
                    env=self.environment(),
                    capture_output=True,
                    timeout=TIMEOUT_SECONDS,
                    check=True,
                )
                assert result.stdout.endswith(b"\n")
                assert b"\r" not in result.stdout, result.stdout

    def test_structured_mixed_results_and_exit_status(self) -> None:
        """Successful and failed files survive JSON/CSV output with diagnostics on stderr."""
        tone = self.copy_fixture(destination='Łódź, "テスト".wav' if os.name != "nt" else "Łódź, テスト.wav")
        broken = self.copy_fixture("broken.wav")
        records = self.analyze(tone, broken, expected=2)
        assert {record["path"] for record in records} == {str(tone), str(broken)}
        by_name = {record["name"]: record for record in records}
        assert by_name[tone.name]["status"] == "analyzed"
        assert by_name[tone.name]["peakDbfs"] == -6.02
        assert by_name[tone.name]["sampleRate"] == 44_100
        assert by_name[broken.name]["status"] == "failed"
        assert by_name[broken.name]["error"]
        assert broken.name in str(self.invocations[-1]["stderr"])
        result = self.invoke("--refresh", "--output", "csv", tone, broken, expected=2)
        reader = csv.DictReader(io.StringIO(result.stdout))
        assert reader.fieldnames == FIELDS
        rows = list(reader)
        assert len(rows) == 2
        assert {row["name"] for row in rows} == {tone.name, broken.name}
        assert all(None not in row for row in rows), "CSV fields must remain correctly escaped"
        assert broken.name in result.stderr

    def test_discovery_relative_unicode_duplicates_and_recursion(self) -> None:
        """The entry point resolves cwd/default roots and preserves discovery semantics."""
        first = self.copy_fixture(destination="A Łódź テスト.wav")
        second = self.copy_fixture("sine_mono_24000_16.wav", "nested/B child.wav")
        (self.audio / "ignored.txt").write_text("not audio", encoding="utf-8")
        records = self.analyze()
        assert [record["path"] for record in records] == [str(first)]
        records = self.analyze(".", first.name, first)
        assert [record["path"] for record in records] == [str(first)]
        result = self.invoke("--recurse", "--sort", "name", "--output", "json", ".", first.name)
        records = json.loads(result.stdout)
        assert [record["name"] for record in records] == sorted([first.name, second.name], key=str.casefold)
        assert {record["path"] for record in records} == {str(first), str(second)}
        # Hidden folders are skipped with everything below them, and the rarer WAV and AIFF extensions are found.
        self.copy_fixture(destination=".hidden/C hidden.wav")
        self.copy_fixture(destination="nested/.trash/deeper/D hidden.wav")
        third = self.copy_fixture(destination="nested/E long extension.wave")
        fourth = self.copy_fixture("sine_stereo_44100_16.aif", "nested/F compressed type.aifc")
        result = self.invoke("--recurse", "--sort", "path", "--output", "json", ".")
        paths = [record["path"] for record in json.loads(result.stdout)]
        assert paths == [str(first), str(second), str(third), str(fourth)]
        # A hidden folder that is named explicitly is read like any other.
        assert [record["name"] for record in self.analyze(".hidden")] == ["C hidden.wav"]

    @unittest.skipUnless(sys.platform == "win32", "Only Windows stores names that are not valid Unicode")
    def test_names_that_are_not_valid_unicode_are_skipped_with_a_reason(self) -> None:
        """A name with half of a surrogate pair is never analyzed, and a literal U+FFFD is an ordinary character."""
        message = "Names that are not valid Unicode are not analyzed"
        valid = self.copy_fixture(destination="take-\ufffd.wav")
        invalid = self.copy_fixture(destination="take-\udc80.wav")
        self.copy_fixture(destination="folder-\udc81/inside.wav")
        (self.audio / "notes-\udc80.txt").write_text("not audio", encoding="utf-8")
        printed = str(invalid).replace("\udc80", "\ufffd")

        # Files inside a folder are skipped with a warning, which does not fail the run.
        result = self.invoke("--recurse", "--output", "json", self.audio)
        assert [record["path"] for record in json.loads(result.stdout)] == [str(valid)]
        assert result.stderr.count(f"Warning: {message}") == 2, result.stderr
        assert f'Warning: {message}: "{printed}"' in result.stderr
        with closing(sqlite3.connect(self.database)) as connection, connection:
            assert connection.execute("SELECT file_path FROM file_analysis").fetchall() == [(str(valid),)]

        # A file that is named itself was asked for, so leaving it out fails the run and is reported once.
        result = self.invoke("--output", "json", valid, invalid, expected=2)
        assert [record["path"] for record in json.loads(result.stdout)] == [str(valid)]
        assert result.stderr.count(message) == 1, result.stderr
        assert "Warning" not in result.stderr

        # Normalization leaves the file alone too.
        result = self.invoke("--normalize", "--delete", "--output", "json", self.audio)
        assert len(json.loads(result.stdout)) == 1
        assert invalid.is_file()

    def test_symbolic_links_have_the_size_of_their_target(self) -> None:
        """A link to an audio file is analyzed and cached like the file, and one without a target is skipped."""
        target = self.copy_fixture(destination="target/tone.wav")
        link = self.audio / "link.wav"
        try:
            link.symlink_to(target)
            (self.audio / "dangling.wav").symlink_to(self.audio / "missing.wav")
        except OSError as error:
            self.skipTest(f"This host cannot create symbolic links: {error}")
        records = self.analyze()
        assert [(record["path"], record["status"]) for record in records] == [(str(link), "analyzed")]
        assert self.database_row(link)["file_size"] == target.stat().st_size
        assert self.analyze()[0]["status"] == "cached"
        # A changed target makes the cached result stale.
        target.write_bytes((FIXTURES / "sine_mono_24000_16.wav").read_bytes())
        assert self.analyze()[0]["status"] == "analyzed"

    @unittest.skipUnless(sys.platform == "darwin", "Only macOS takes both spellings for the same name")
    def test_both_spellings_of_an_accented_name_share_one_cached_result(self) -> None:
        """A name whose accent is a character of its own has the cache key of the composed name."""
        source = self.copy_fixture(destination=unicodedata.normalize("NFD", "Café Łódź テスト.wav"))
        composed = source.with_name(unicodedata.normalize("NFC", source.name))
        assert composed.name != source.name
        assert self.analyze(source)[0]["status"] == "analyzed"
        assert self.database_row(composed)["file_size"] == source.stat().st_size
        assert self.analyze(composed)[0]["status"] == "cached"
        result = self.invoke("--output", "json", self.audio)
        assert [record["status"] for record in json.loads(result.stdout)] == ["cached"]
        with closing(sqlite3.connect(self.database)) as connection, connection:
            assert connection.execute("SELECT count(*) FROM file_analysis").fetchone() == (1,)

    def test_paths_beyond_the_classic_windows_limit(self) -> None:
        """A file whose path is longer than 260 characters is found, cached, and normalized like any other."""
        if not long_paths_enabled():
            self.skipTest("Long paths are turned off in the registry of this host")
        folder = self.audio
        while len(str(folder)) < LONG_PATH_FOLDER_LENGTH - 60:
            folder /= "folder with a long name"
        folder /= "f" * (LONG_PATH_FOLDER_LENGTH - len(str(folder)) - 1)
        source = self.copy_fixture(destination=str((folder / f"{'n' * 57}.wav").relative_to(self.audio)))
        assert len(str(source)) == LONG_PATH_FOLDER_LENGTH + 62
        result = self.invoke("--recurse", "--output", "json", self.audio)
        records = json.loads(result.stdout)
        assert [(record["path"], record["status"]) for record in records] == [(str(source), "analyzed")]
        assert self.database_row(source)["file_size"] == source.stat().st_size
        assert self.analyze(source)[0]["status"] == "cached"
        result = self.invoke("--normalize", "--delete", "--peak", "-1", "--output", "json", source)
        records = json.loads(result.stdout)
        output = Path(str(records[0]["path"]))
        assert output.parent == folder
        assert records[0]["peakDbfs"] == -1.0
        assert [path.name for path in folder.iterdir()] == [output.name]

    def test_restart_cache_reuse_identity_invalidation_and_refresh(self) -> None:
        """Separate processes reuse cached measurements and replace them only when required."""
        source = self.copy_fixture()
        cold = self.analyze(source)[0]
        assert cold["status"] == "analyzed"
        initial = self.database_row(source)
        assert initial["file_size"] == source.stat().st_size
        self.mark_cache_timestamp(source)
        warm = self.analyze(source)[0]
        assert warm["status"] == "cached"
        assert self.database_row(source)["updated_at_ms"] == 1
        assert warm["peakDbfs"] == cold["peakDbfs"]
        source_stat = source.stat()
        os.utime(source, ns=(source_stat.st_atime_ns, source_stat.st_mtime_ns + 2_000_000_000))
        changed = self.analyze(source)[0]
        assert changed["status"] == "analyzed"
        updated = self.database_row(source)
        assert updated["modified_time_ms"] != initial["modified_time_ms"]
        assert updated["updated_at_ms"] != 1
        self.mark_cache_timestamp(source)
        refreshed = self.analyze(source, refresh=True)[0]
        assert refreshed["status"] == "analyzed"
        assert self.database_row(source)["updated_at_ms"] != 1

    def test_loudness_target_and_true_peak_ceiling(self) -> None:
        """Loudness mode reaches a safe target while respecting the shared true-peak ceiling."""
        source = self.copy_fixture()
        result = self.invoke("--normalize", "--delete", "--lufs", "-14", "--output", "json", source)
        record = json.loads(result.stdout)[0]
        assert abs(float(record["integratedLufs"]) + 14.0) <= 0.02
        assert float(record["truePeakDbtp"]) <= -0.29
        assert Path(str(record["path"])).is_file()
        assert not source.exists()

    def test_force_preserves_existing_output_until_explicitly_requested(self) -> None:
        """An output collision fails without force and replaces it only with an explicit force option."""
        source = self.copy_fixture(destination="force.wav")
        output = self.copy_fixture("sine_stereo_44100_16.aif", "force.aif")
        original = output.read_bytes()
        rejected = self.invoke("--normalize", "--delete", "--peak", "-1", "--output", "json", source, expected=2)
        assert json.loads(rejected.stdout)[0]["status"] == "failed"
        assert source.exists()
        assert output.read_bytes() == original
        forced = self.invoke("--normalize", "--delete", "--force", "--peak", "-1", "--output", "json", source)
        assert json.loads(forced.stdout)[0]["peakDbfs"] == -1.0
        assert output.exists()
        assert output.read_bytes() != original
        assert not source.exists()
        assert list(self.audio.iterdir()) == [output]

    def test_list_and_completion_leave_machine_output_clean(self) -> None:
        """An isolated empty plugin list never scans installed plugins and completions need no storage."""
        listed = self.invoke("list")
        assert listed.stdout == ""
        assert "No plugins found" in listed.stderr
        completion_root = self.root / "completion-only"
        for shell in ("bash", "zsh", "fish", "powershell"):
            with self.subTest(shell=shell):
                result = self.invoke("completion", shell, data_root=str(completion_root))
                assert result.stdout.strip()
                assert "normalize" in result.stdout
                assert "process" in result.stdout
                assert "preset" in result.stdout
                assert result.stderr == ""
        assert not completion_root.exists()

    def test_gain_refusal_and_shared_output_name_keep_originals(self) -> None:
        """Near-silent inputs and colliding batch destinations fail without losing originals."""
        silent = self.copy_fixture("silence_stereo_44100_16.wav", "silent.wav")
        original = silent.read_bytes()
        result = self.invoke("--normalize", "--delete", "--output", "json", silent, expected=2)
        assert json.loads(result.stdout)[0]["status"] == "failed"
        assert silent.read_bytes() == original
        assert not silent.with_suffix(".aif").exists()
        quiet = self.audio / "near-silent.wav"
        with wave.open(str(quiet), "wb") as audio:
            audio.setparams((2, 2, 44_100, 44_100, "NONE", "not compressed"))
            audio.writeframes(struct.pack("<hhhh", 1, 1, -1, -1) * 22_050)
        result = self.invoke("--normalize", "--delete", "--output", "json", quiet, expected=2)
        assert "40 dB" in str(json.loads(result.stdout)[0]["error"])
        assert quiet.exists()
        assert not quiet.with_suffix(".aif").exists()
        first = self.copy_fixture(destination="shared.wav")
        second = self.copy_fixture("sine_stereo_44100_16.flac", "shared.flac")
        result = self.invoke("--normalize", "--delete", "--output", "json", first, second, expected=2)
        records = json.loads(result.stdout)
        assert len(records) == 2
        assert sorted(record["status"] for record in records) == ["analyzed", "failed"]
        assert first.with_suffix(".aif").exists()
        assert sum(path.exists() for path in (first, second)) == 1

    def test_sources_reaching_one_output_through_an_aliased_folder_conflict_in_path_order(self) -> None:
        """The source whose full path sorts first as text wins, whatever order the sources are given in."""
        real = self.audio / "real"
        real.mkdir()
        # The alias sorts before the folder as text, and after it when paths are compared folder by folder.
        alias = self.audio / "real-2"
        if sys.platform == "win32":
            _winapi.CreateJunction(str(real), str(alias))
        else:
            alias.symlink_to(real, target_is_directory=True)
        loser = self.copy_fixture(destination="real/song.wav")
        shutil.copyfile(FIXTURES / "sine_stereo_44100_16.flac", real / "song.flac")
        winner = alias / "song.flac"
        for sources in ((loser, winner), (winner, loser)):
            with self.subTest(first=sources[0].parent.name):
                result = self.invoke("--normalize", "--delete", "--output", "json", *sources, expected=2)
                failed = [record for record in json.loads(result.stdout) if record["status"] == "failed"]
                assert [record["path"] for record in failed] == [str(loser)], result.stdout
                assert "Another selected file is also written to song.aif" in str(failed[0]["error"])
                assert loser.exists()
                (real / "song.aif").unlink()
                shutil.copyfile(FIXTURES / "sine_stereo_44100_16.flac", real / "song.flac")

    def test_output_names_that_differ_only_in_non_ascii_case_conflict(self) -> None:
        """Both writers follow the case rules of the file system, so forcing one output never replaces another."""
        commands: dict[str, tuple[str | Path, ...]] = {
            "normalize": ("--normalize",),
            "process": ("process", "--preset", self.plugin_preset(0.5, 1, 0)),
        }
        for command, arguments in commands.items():
            for rival, fixture in (("été.aif", "sine_stereo_44100_16.aif"), ("été.flac", "sine_stereo_44100_16.flac")):
                with self.subTest(command=command, rival=rival):
                    folder = f"{command} {rival}"
                    upper = self.copy_fixture(destination=f"{folder}/Été.wav")
                    lower = self.copy_fixture(fixture, f"{folder}/{rival}")
                    if not upper.with_name("ÉTÉ.WAV").exists():
                        self.skipTest("The file system tells names apart by case")
                    sources = {upper: upper.read_bytes(), lower: lower.read_bytes()}
                    result = self.invoke(
                        *arguments, "--delete", "--force", "--output", "json", upper, lower, expected=2
                    )
                    failed = [record for record in json.loads(result.stdout) if record["status"] == "failed"]
                    assert len(failed) == 1, result.stdout
                    assert "Another selected file is also written to" in str(failed[0]["error"])
                    refused = Path(str(failed[0]["path"]))
                    assert refused.read_bytes() == sources[refused], "The refused source must stay unchanged"
                    names = [path.suffix for path in upper.parent.iterdir()]
                    assert len(names) == 2, "Neither recording may be lost"
                    assert names.count(".aif") == 1, "The accepted source must be written"

    @unittest.skipUnless(os.name == "nt", "Only Windows refuses to delete read-only and open files")
    def test_an_output_that_cannot_be_replaced_leaves_no_backup(self) -> None:
        """A read-only or locked output stays in place with its source, without links or temporary files beside it."""
        for state in ("read-only", "locked"):
            with self.subTest(state=state):
                source = self.copy_fixture(destination=f"{state}/song.wav")
                output = self.copy_fixture("sine_stereo_44100_16.aif", f"{state}/song.aif")
                contents = {path: path.read_bytes() for path in (source, output)}
                if state == "read-only":
                    output.chmod(stat.S_IREAD)
                # Python opens files without sharing them for deletion, as many players do.
                with output.open("rb") if state == "locked" else contextlib.nullcontext():
                    result = self.invoke("--normalize", "--delete", "--force", "--output", "json", source, expected=2)
                record = json.loads(result.stdout)[0]
                assert "Could not move the existing output file aside" in str(record["error"]), result.stdout
                assert {path: path.read_bytes() for path in source.parent.iterdir()} == contents
                output.chmod(stat.S_IREAD | stat.S_IWRITE)

    @unittest.skipUnless(os.name == "nt", "Only Windows refuses to replace a read-only or open file")
    def test_a_source_that_cannot_be_rewritten_in_place_is_left_alone(self) -> None:
        """A read-only or locked .aif source keeps its audio, with no recovered copy or temporary file beside it."""
        commands: dict[str, tuple[str | Path, ...]] = {
            "normalize": ("--normalize", "--delete"),
            "process": ("process", "--delete", "--preset", self.plugin_preset(0.5, 1, 0)),
        }
        for command, arguments in commands.items():
            for state in ("read-only", "locked"):
                with self.subTest(command=command, state=state):
                    source = self.copy_fixture("sine_stereo_44100_16.aif", f"{command} {state}/song.aif")
                    contents = {source: source.read_bytes()}
                    if state == "read-only":
                        source.chmod(stat.S_IREAD)
                    # Python opens files without sharing them for deletion, as many players do.
                    with source.open("rb") if state == "locked" else contextlib.nullcontext():
                        result = self.invoke(*arguments, "--output", "json", source, expected=2)
                    record = json.loads(result.stdout)[0]
                    error = (
                        "Could not replace the original file with the new audio. The original file was left unchanged."
                    )
                    assert record["error"] == error, result.stdout
                    assert {path: path.read_bytes() for path in source.parent.iterdir()} == contents
                    source.chmod(stat.S_IREAD | stat.S_IWRITE)

    @unittest.skipUnless(os.name == "nt", "File attributes exist only on Windows")
    def test_converted_files_are_not_marked_as_temporary(self) -> None:
        """Backup tools skip files with the temporary attribute."""
        source = self.copy_fixture(destination="song.wav")
        self.invoke("--normalize", "--delete", source)
        # The type checker knows the Windows file attributes only behind this platform check.
        assert sys.platform == "win32"
        attributes = source.with_suffix(".aif").stat().st_file_attributes
        assert not attributes & stat.FILE_ATTRIBUTE_TEMPORARY, hex(attributes)

    def test_descriptive_aiff_chunks_survive_rewriting(self) -> None:
        """Names, comments, markers, and instrument settings are copied byte for byte, separately from the tags."""
        marker = struct.pack(">HHIB", 1, 7, 22_050, 5) + b"Intro"
        comment = struct.pack(">HIHH", 1, 3_800_000_000, 7, 4) + b"Note"
        loops = struct.pack(">HHHHHH", 1, 7, 7, 0, 0, 0)
        instrument = struct.pack(">bbbbbbh", 60, -5, 0, 127, 1, 127, -3) + loops
        before = [(b"NAME", b"Odd name"), (b"MARK", marker), (b"COMT", comment), (b"INST", instrument)]
        after = [(b"AUTH", b"Author"), (b"(c) ", b"2026"), (b"ANNO", b"First"), (b"ANNO", b""), (b"ANNO", b"Last one")]
        tag = [(b"ID3 ", id3v24_tag([(b"TIT2", 0, b"\x03Title")]))]
        commands: dict[str, tuple[str | Path, ...]] = {
            "normalize": ("--normalize", "--delete"),
            "process": ("process", "--delete", "--preset", self.plugin_preset(0.5, 1, 0)),
        }
        for command, arguments in commands.items():
            for name, tags in (("in place/song.aif", tag), ("converted/song.aiff", [])):
                with self.subTest(command=command, name=name):
                    source = self.copy_fixture("sine_stereo_44100_16.aif", f"{command}/{name}")
                    chunks = [chunk for chunk in aiff_chunks(source.read_bytes()) if chunk[0] in {b"COMM", b"SSND"}]
                    write_aiff(source, [chunks[0], *before, (b"APPL", b"stocdata"), *tags, chunks[1], *after])
                    self.invoke(*arguments, source)
                    written = aiff_chunks(source.with_suffix(".aif").read_bytes())
                    copied = [chunk for chunk in written if chunk[0] not in {b"COMM", b"SSND"}]
                    assert copied[: len(before + after)] == before + after
                    assert [identifier for identifier, _ in copied[len(before + after) :]] == [
                        identifier for identifier, _ in tags
                    ]

    def test_tags_in_unusual_forms_survive_normalization(self) -> None:
        """Dates that are no timestamps and tags in rare places are copied with their text."""
        fields = {"TBPM": "123", "TKEY": "Dm"}
        cases = {
            "date_with_day_first.mp3": {"TDRC": "2021-25-12"},
            "date_range.mp3": {"TDRC": "1999-2001"},
            "date_with_slashes.mp3": {"TDRC": "2021/05/03"},
            "date_with_month_name.mp3": {"TDRC": "May 2021"},
            "date_with_spaces_id3v23.mp3": {"TDRC": "2021 05 03"},
            "date_with_swapped_tdat_id3v23.mp3": {"TDRC": "2021-25-12"},
            "two_foreign_objects.mp3": {**fields, "TALB": "Object Album"},
            "three_foreign_objects.aif": {**fields, "TALB": "Object Album"},
            "broadcast_wave.bwf": {**fields, "TALB": "Rare Album"},
            "extended_header_id3v23.mp3": {**fields, "TALB": "Rare Album"},
            "ape_tag.mp3": {"TBPM": "124", "TKEY": "Em", "TDRC": "2018", "TALB": "Ape Album"},
            "vorbis_key_and_year.flac": {"TKEY": "F#m"},
            "vorbis_preferred_fields.flac": {"TKEY": "Gm", "TDRC": "2021-03-04"},
            "id3v1_behind_padding.mp3": {"TDRC": "1998", "TALB": "Old Album"},
            "plain_frame_sizes.mp3": {**fields, "TALB": "Rare Album"},
        }
        for name, expected in cases.items():
            with self.subTest(source=name):
                source = self.copy_fixture(f"track_info/{name}", name)
                self.invoke("--normalize", "--delete", source)
                written = dict(aiff_chunks(source.with_suffix(".aif").read_bytes()))
                frames = id3v24_texts(written.get(b"ID3 ", b""))
                assert {key: frames.get(key) for key in expected} == expected

    def test_in_place_aif_keeps_path_and_cleans_temporary_outputs(self) -> None:
        """AIFF normalization publishes at the original path and retains no transaction files."""
        source = self.copy_fixture("sine_stereo_44100_16.aif")
        result = self.invoke("--normalize", "--delete", "--peak", "-1", "--output", "json", source)
        record = json.loads(result.stdout)[0]
        assert record["path"] == str(source)
        assert record["peakDbfs"] == -1.0
        assert list(self.audio.iterdir()) == [source]
        assert self.analyze(source, refresh=True)[0]["peakDbfs"] == -1.0

    def test_in_place_aif_keeps_the_spelling_of_its_extension(self) -> None:
        """A source that already is its output keeps its name on disk and in the report, whatever its case."""
        for name in ("Upper.AIF", "Mixed.Aif"):
            with self.subTest(name=name):
                source = self.copy_fixture("sine_stereo_44100_16.aif", f"{name}/{name}")
                result = self.invoke("--normalize", "--delete", "--peak", "-1", "--output", "json", source)
                record = json.loads(result.stdout)[0]
                assert record["path"] == str(source)
                assert record["name"] == name
                assert [path.name for path in source.parent.iterdir()] == [name]
                assert self.analyze(source)[0]["path"] == str(source)

    def test_eight_bit_source_is_normalized_to_sixteen_bit_output(self) -> None:
        """Sources below 16 bits are written as 16-bit AIFF at the peak target."""
        source = self.copy_fixture("sine_stereo_44100_8.wav")
        result = self.invoke("--normalize", "--delete", "--peak", "-1", "--output", "json", source)
        record = json.loads(result.stdout)[0]
        assert record["peakDbfs"] == -1.0
        assert record["bitsPerSample"] == 16
        output = Path(str(record["path"]))
        info = AIFF(output).info
        assert info is not None
        assert info.bits_per_sample == 16

    def check_damaged_source(self, name: str, contents: bytes, frames: int, notice: str | None) -> None:
        """Analysis and normalization must both see every frame that is present, and only a real loss is reported."""
        with self.subTest(source=name):
            source = self.audio / name
            source.write_bytes(contents)
            self.analyze(source)
            assert self.database_row(source)["length_in_samples"] == frames
            result = self.invoke("--normalize", "--delete", "--peak", "-1", "--output", "json", source)
            output = Path(str(json.loads(result.stdout)[0]["path"]))
            info = AIFF(output).info
            assert info is not None
            assert info.length * info.sample_rate == frames
            reported = result.stdout + result.stderr
            if notice is None:
                assert "failed to decode" not in reported, reported
                assert "the file states" not in reported, reported
            else:
                assert notice in reported, reported

    def test_wav_sizes_beyond_the_file_keep_the_audio(self) -> None:
        """Pipes and interrupted downloads leave WAV sizes larger than the file, whose audio is still complete."""
        tone = (FIXTURES / TONE).read_bytes()
        sizes = tone.index(b"data") + 4
        samples = sizes + 4
        streamed = with_number(with_number(tone, 4, "<I", 0xFFFFFFFF), sizes, "<I", 0xFFFFFFFF)
        self.check_damaged_source("streamed.wav", streamed, 44_100, None)
        overstated = with_number(with_number(tone, 4, "<I", len(tone) - 4), sizes, "<I", 44_100 * 4 + 4)
        self.check_damaged_source("overstated.wav", overstated, 44_100, None)
        self.check_damaged_source(
            "cut.wav",
            tone[: samples + 20_000 * 4 + 1],
            20_000,
            "The audio ended at sample 20000 of the 44100 the file states",
        )

    def test_damaged_flac_keeps_its_timeline(self) -> None:
        """A lost frame becomes silence, a cut file ends early, and a copied section starts at its first frame."""
        tone = (FIXTURES / "sine_stereo_44100_16.flac").read_bytes()
        damaged = bytearray(tone)
        start = flac_frame_offset(tone, 5) + 100
        damaged[start : start + 100] = bytes(100)
        self.check_damaged_source(
            "damaged.flac", bytes(damaged), 44_100, "1 audio section(s) failed to decode, first at sample 5120"
        )
        self.check_damaged_source(
            "cut.flac",
            tone[: flac_frame_offset(tone, 20) + 50],
            20_480,
            "The audio ended at sample 20480 of the 44100 the file states",
        )
        self.check_damaged_source(
            "copied.flac",
            tone[: flac_frame_offset(tone, 0)] + tone[flac_frame_offset(tone, 10) :],
            33_860,
            "The audio ended at sample 33860 of the 44100 the file states",
        )

    def test_flac_with_data_after_the_audio_keeps_its_last_frame(self) -> None:
        """Tags of other formats behind the audio do not belong to the last frame."""
        tone = (FIXTURES / "sine_stereo_44100_16.flac").read_bytes()
        id3v1 = b"TAG" + b"Title".ljust(125, b"\0")
        ape = b"APETAGEX" + struct.pack("<IIII", 2000, 32, 0, 0) + bytes(8)
        for name, trailing in [("id3v1.flac", id3v1), ("ape.flac", ape + id3v1), ("other.flac", b"\xff" * 5000)]:
            self.check_damaged_source(name, tone + trailing, 44_100, None)

    def test_mp3_length_counts_the_frames_that_are_present(self) -> None:
        """MPEG-2 frames hold half as many samples, and a cut file ends at its last complete frame."""
        for name, frames in [
            ("sine_stereo_22050_64k.mp3", 41 * 576 - 47 - 990),
            ("sine_stereo_22050_64k_no_xing.mp3", 41 * 576 - 529),
            ("sine_mono_11025_32k.mp3", 22 * 576 - 47 - 1071),
        ]:
            self.check_damaged_source(name, (FIXTURES / name).read_bytes(), frames, None)
        tone = (FIXTURES / "sine_stereo_44100_320k.mp3").read_bytes()
        cut = tone[: len(tone) // 2]
        # A frame at 320 kbit/s takes up to 1045 bytes. The first one holds the tag instead of audio,
        # and the delay of the encoder and the decoder takes 1105 samples.
        frames = (len(cut) // 1045 - 1) * 1152 - 1105
        notice = f"The audio ended at sample {frames} of the 44100 the file states"
        self.check_damaged_source("cut.mp3", cut, frames, notice)
        # The audio does not always start right after the first tag.
        empty_tag = b"ID3\x04" + bytes(6)
        assert cut.startswith(b"ID3")
        self.check_damaged_source("cut_with_two_tags.mp3", empty_tag + cut, frames, notice)
        self.check_damaged_source("cut_with_padding.mp3", empty_tag + bytes(300) + cut[20:], frames, notice)

    def test_truncated_aiff_is_refused_and_kept(self) -> None:
        """An AIFF that ends inside its audio must never be replaced with what a reader makes of it."""
        tone = (FIXTURES / "sine_stereo_44100_16.aif").read_bytes()
        source = self.audio / "cut.aif"
        for contents in [tone[:-2], tone[: len(tone) // 2]]:
            source.write_bytes(contents)
            for _ in range(5):
                result = self.invoke("--normalize", "--delete", "--refresh", "--output", "json", source, expected=2)
                assert "Unsupported or unreadable audio file" in result.stdout
                assert source.read_bytes() == contents
                assert list(self.audio.iterdir()) == [source]

    def test_aiff_header_limits_the_audio(self) -> None:
        """The frame count of an AIFF header decides where its audio ends, not the size of the sample data."""
        source = self.copy_fixture("sine_stereo_44100_16.aif")
        chunks = [
            (name, with_number(data, 2, ">I", 22_050) if name == b"COMM" else data)
            for name, data in aiff_chunks(source.read_bytes())
        ]
        write_aiff(source, chunks)
        assert self.analyze(source)[0]["durationSeconds"] == 0.5

    def test_extensible_wav_reports_its_valid_bits(self) -> None:
        """Samples can use fewer bits than their container, and the output then needs only those bits."""
        subformat = bytes.fromhex("0100000000001000800000aa00389b71")
        header = struct.pack("<HHIIHHHHI", 0xFFFE, 1, 44_100, 44_100 * 4, 4, 32, 22, 24, 4) + subformat
        samples = b"".join(struct.pack("<i", int(0x400000 * math.sin(index * 0.1)) << 8) for index in range(44_100))
        chunks = b"fmt " + struct.pack("<I", len(header)) + header + b"data" + struct.pack("<I", len(samples)) + samples
        source = self.audio / "valid_bits.wav"
        source.write_bytes(b"RIFF" + struct.pack("<I", len(chunks) + 4) + b"WAVE" + chunks)
        assert self.analyze(source)[0]["bitsPerSample"] == 24
        result = self.invoke("--normalize", "--delete", "--peak", "-1", "--output", "json", source)
        assert json.loads(result.stdout)[0]["bitsPerSample"] == 24

    def test_processing_refuses_a_source_without_audio(self) -> None:
        """A plugin chain has nothing to render from an empty file, so the file must stay as it is."""
        tone = (FIXTURES / TONE).read_bytes()
        sizes = tone.index(b"data") + 4
        empty = with_number(with_number(tone, 4, "<I", sizes - 4), sizes, "<I", 0)[: sizes + 4]
        source = self.audio / "empty.wav"
        source.write_bytes(empty)
        preset = self.plugin_preset(1, 1, 256)
        result = self.invoke("process", "-p", preset, "-D", "-o", "json", source, expected=2)
        assert "File contains no audio to process" in result.stdout
        assert source.read_bytes() == empty
        assert not source.with_suffix(".aif").exists()

    def configure_plugin_scan_folder(self, folder: Path) -> None:
        """Point the rescan of the CLI under test at a single custom VST3 folder in its own storage format."""
        if self.executable.name.startswith("audiobatch-rs"):
            known = self.storage / "AudioBatch-rs/plugins.json"
            known.parent.mkdir(parents=True, exist_ok=True)
            known.write_text(json.dumps({"custom_folders": [str(folder)]}), encoding="utf-8")
            return
        settings = self.storage / "AudioBatch/settings/AudioBatch.settings"
        settings.parent.mkdir(parents=True, exist_ok=True)
        settings.write_text(
            '<?xml version="1.0" encoding="UTF-8"?>\n<PROPERTIES>\n'
            f'  <VALUE name="lastPluginScanPath_VST3" val={quoteattr(str(folder))}/>\n</PROPERTIES>\n',
            encoding="utf-8",
        )

    def test_interrupted_plugin_rescan_exits_with_interrupted_status(self) -> None:
        """Ctrl-C during a rescan stops between bundles, saves the partial list, and exits with 130."""
        if self.test_plugin is None:
            self.skipTest("Pass --test-plugin to scan the AudioBatch Test MS bundle")
        folder = self.root / "plugins"
        # Several copies keep the scan running long enough for the interruption to land between bundles.
        for index in range(PLUGIN_SCAN_COPIES):
            shutil.copytree(self.test_plugin, folder / f"AudioBatch Test MS {index}.vst3")
        self.configure_plugin_scan_folder(folder)
        environment = os.environ.copy()
        environment.update(AUDIOBATCH_DATA_ROOT=str(self.storage), NO_COLOR="1", TERM="dumb")
        flags = subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0
        with subprocess.Popen(  # noqa: S603
            [str(self.executable), "list", "--rescan"],
            cwd=self.root,
            env=environment,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            creationflags=flags,
        ) as child:
            deadline = time.monotonic() + TIMEOUT_SECONDS
            # The scan has begun once the worker process that loads the bundles is running.
            while child.poll() is None and not psutil.Process(child.pid).children():
                if time.monotonic() >= deadline:
                    child.kill()
                    self.fail("The rescan did not start a scan worker")
                threading.Event().wait(0.005)
            assert child.poll() is None, "The rescan completed before the interruption"
            child.send_signal(signal.CTRL_BREAK_EVENT if os.name == "nt" else signal.SIGINT)
            stdout, stderr = child.communicate(timeout=TIMEOUT_SECONDS)
        assert child.returncode == INTERRUPTED_EXIT_CODE, stderr
        assert "Interrupted. Plugin scan cancelled." in stderr
        assert stdout == ""

    def test_tag_with_a_malformed_frame_keeps_the_readable_frames(self) -> None:
        """A frame that a tag library rejects removes only itself from the normalized output's tags."""
        source = self.audio / "malformed.mp3"
        tag = id3v24_tag(
            [
                (b"TIT2", 0, b"\x03Salvaged Title"),
                (b"TPE1", 0, b"\x03Salvaged Artist"),
                # A compressed frame needs a four-byte data length indicator, but this body has one byte.
                (b"TXXX", ID3_COMPRESSION_FLAG, b"\x00"),
            ]
        )
        source.write_bytes(tag + without_id3((FIXTURES / "sine_stereo_44100_320k.mp3").read_bytes()))
        result = self.invoke("--normalize", "--delete", "--peak", "-1", "--output", "json", source)
        output = Path(str(json.loads(result.stdout)[0]["path"]))
        assert not source.exists()
        tags = AIFF(output).tags
        assert tags is not None
        assert str(tags["TIT2"]) == "Salvaged Title"
        assert str(tags["TPE1"]) == "Salvaged Artist"

    def test_frames_that_id3v24_dropped_are_not_copied_from_an_older_tag(self) -> None:
        """An ID3v2.3 source keeps its date as one frame, without the frames ID3v2.4 has no place for."""
        obsolete = [
            (b"EQUA", 0, bytes((16, 0x80, 0x64, 0, 3))),
            (b"RVAD", 0, bytes((3, 16, 0, 1, 0, 1, 0, 2, 0, 2))),
            (b"TDAT", 0, b"\x001503"),
            (b"TIME", 0, b"\x001245"),
            (b"TRDA", 0, b"\x0015th March"),
            (b"TSIZ", 0, b"\x001234"),
        ]
        cases = {
            "dated": ([(b"TIT2", 0, b"\x00Dated"), (b"TYER", 0, b"\x002001"), *obsolete], {"TIT2", "TDRC"}),
            "undated": ([(b"TIT2", 0, b"\x00Undated"), *obsolete], {"TIT2"}),
        }
        audio = without_id3((FIXTURES / "sine_stereo_44100_320k.mp3").read_bytes())
        for name, (frames, expected) in cases.items():
            with self.subTest(source=name):
                source = self.audio / f"{name}.mp3"
                source.write_bytes(id3v23_tag(frames) + audio)
                self.invoke("--normalize", "--delete", "--peak", "-1", source)
                written = dict(aiff_chunks(source.with_suffix(".aif").read_bytes()))
                tag = written.get(b"ID3 ", b"")
                assert set(id3v24_frame_ids(tag)) == expected
                if "TDRC" in expected:
                    assert id3v24_texts(tag)["TDRC"] == "2001-03-15T12:45"

    def long_source(self, seconds: int = 30) -> Path:
        """Create a sparse PCM input that is long enough for cancellation not to race its decoding."""
        source = self.audio / "interrupt.wav"
        rate = 96_000
        frames = rate * seconds
        size = frames * 4
        with source.open("wb") as audio:
            audio.write(
                struct.pack(
                    "<4sI4s4sIHHIIHH4sI",
                    b"RIFF",
                    size + 36,
                    b"WAVE",
                    b"fmt ",
                    16,
                    1,
                    2,
                    rate,
                    rate * 4,
                    4,
                    16,
                    b"data",
                    size,
                )
            )
            audio.write(struct.pack("<hh", 16_384, -16_384) * rate)
            audio.seek(44 + size - 4)
            audio.write(struct.pack("<hh", 16_384, -16_384))
        return source

    def interrupt_run(  # noqa: PLR0913 - Independent subprocess controls keep each cancellation boundary explicit.
        self,
        source: Path,
        *,
        normalize: bool,
        twice: bool = False,
        preset: Path | str | None = None,
        additional: tuple[Path, ...] = (),
        output_format: str = "json",
        ready_for: Path | None = None,
    ) -> tuple[str, str]:
        """Interrupt a live isolated child at a file-system readiness boundary, with bounded cleanup."""
        environment = os.environ.copy()
        environment.update(AUDIOBATCH_DATA_ROOT=str(self.storage), NO_COLOR="1", TERM="dumb")
        command = [str(self.executable)]
        if preset is not None:
            command += ["process", "--preset", str(preset), "--delete"]
        command += ["--jobs", "1", "--output", output_format, "--sort", "name"]
        if normalize:
            command += ["--normalize", "--delete", "--peak", "-1"]
        command.extend(str(path) for path in (source, *additional))
        baseline = set(self.audio.rglob("*"))
        flags = subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0
        with subprocess.Popen(  # noqa: S603
            command,
            cwd=self.audio,
            env=environment,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            creationflags=flags,
        ) as child:
            stdout: list[str] = []
            stderr: list[str] = []

            def drain(stream: io.TextIOBase, output: list[str]) -> None:
                """Drain pipes concurrently so a verbose debug child cannot deadlock before readiness."""
                output.append(stream.read())

            readers = [
                threading.Thread(target=drain, args=(child.stdout, stdout)),
                threading.Thread(target=drain, args=(child.stderr, stderr)),
            ]
            for reader in readers:
                reader.start()
            deadline = time.monotonic() + TIMEOUT_SECONDS
            try:
                while child.poll() is None:
                    ready = (
                        (
                            any(path not in baseline for path in self.audio.rglob("*"))
                            and (
                                ready_for is None
                                or any(
                                    ready_for.stem in path.name and path not in baseline
                                    for path in self.audio.rglob("*")
                                )
                            )
                        )
                        if normalize or preset is not None
                        else any(Path(file.path) == source for file in psutil.Process(child.pid).open_files())
                    )
                    if ready:
                        break
                    if time.monotonic() >= deadline:
                        self.fail("Child did not reach the requested cancellation boundary")
                    threading.Event().wait(0.005)
                assert child.poll() is None, "Child completed before the interruption boundary"
                child.send_signal(signal.CTRL_BREAK_EVENT if os.name == "nt" else signal.SIGINT)
                if twice:
                    # Two separate deliveries exercise the force-exit path without assuming cleanup is slow.
                    threading.Event().wait(0.001)
                    if child.poll() is None:
                        child.send_signal(signal.CTRL_BREAK_EVENT if os.name == "nt" else signal.SIGINT)
                assert child.wait(timeout=TIMEOUT_SECONDS) == 130
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait(timeout=TIMEOUT_SECONDS)
                for reader in readers:
                    reader.join(timeout=TIMEOUT_SECONDS)
                    assert not reader.is_alive()
            text = ("".join(stdout), "".join(stderr))
            self.invocations.append(
                {"command": command, "exit_code": child.returncode, "stdout": text[0], "stderr": text[1]}
            )
            return text

    def test_ctrl_c_processing_keeps_original_and_removes_temporary_outputs(self) -> None:
        """Interrupt a real plugin render after temporary-file creation and drain lifecycle work without deadlock."""
        preset = self.plugin_preset(0.5, 1, 256)
        source = self.long_source()
        self.analyze(source)
        size = source.stat().st_size
        stdout, _ = self.interrupt_run(source, normalize=False, preset=preset)
        assert json.loads(stdout) == []
        assert source.stat().st_size == size
        assert list(self.audio.iterdir()) == [source]

    def test_ctrl_c_analysis_cancels_cleanly(self) -> None:
        """The first interrupt drains analysis without touching the input or printing partial JSON."""
        # An optimized build measures half a minute of audio before a busy host lists its open files.
        source = self.long_source(seconds=300)
        original = source.stat().st_size
        stdout, _ = self.interrupt_run(source, normalize=False)
        assert stdout == ""
        assert source.stat().st_size == original
        assert list(self.audio.iterdir()) == [source]

    def test_repeated_ctrl_c_exits_with_interrupted_status(self) -> None:
        """Repeated interrupts cannot hang shutdown or turn cancellation into a crash status."""
        # An optimized build measures half a minute of audio before a busy host lists its open files.
        source = self.long_source(seconds=300)
        self.interrupt_run(source, normalize=False, twice=True)
        assert source.exists()

    def test_ctrl_c_multifile_normalization_reports_only_completed_work(self) -> None:
        """Interrupted JSON and CSV keep committed outputs and genuine failures, never cancelled/unstarted rows."""
        for output_format in ["json", "csv"]:
            with self.subTest(output_format=output_format):
                folder = self.audio / output_format
                folder.mkdir()
                committed = self.copy_fixture(destination=f"{output_format}/a-committed.wav")
                failure = self.copy_fixture("broken.wav", f"{output_format}/b-failed.wav")
                active = self.long_source()
                active.rename(folder / "c-active.wav")
                active = folder / "c-active.wav"
                unstarted = self.copy_fixture(destination=f"{output_format}/d-unstarted.wav")
                self.analyze(committed, failure, active, unstarted, expected=2)
                stdout, stderr = self.interrupt_run(
                    committed,
                    normalize=True,
                    additional=(failure, active, unstarted),
                    output_format=output_format,
                    ready_for=active,
                )
                rows = json.loads(stdout) if output_format == "json" else list(csv.DictReader(io.StringIO(stdout)))
                assert {Path(row["path"]).name for row in rows} == {"a-committed.aif", "b-failed.wav"}
                assert {row["status"] for row in rows} == {"analyzed", "failed"}
                assert "Analysis failed" in stderr
                assert "b-failed.wav" in stderr
                assert "Normalization failed" not in stderr
                assert "not processed" not in stderr
                assert not committed.exists()
                assert committed.with_suffix(".aif").exists()
                assert active.exists()
                assert unstarted.exists()
                assert set(folder.iterdir()) == {committed.with_suffix(".aif"), failure, active, unstarted}

    def test_ctrl_c_normalization_keeps_original_and_removes_temporary_output(self) -> None:
        """Interrupt only after rendering starts, proving temporary output cleanup rather than startup exit."""
        source = self.long_source()
        self.analyze(source)
        original = source.stat().st_size
        self.interrupt_run(source, normalize=True)
        assert source.stat().st_size == original
        assert list(self.audio.iterdir()) == [source]

    def test_normalization_disposal_output_identity_and_restart(self) -> None:
        """CLI options reach the writer/disposer and persist the committed output, not its source."""
        source = self.copy_fixture(destination="Łódź テスト.wav")
        self.analyze(source)
        result = self.invoke("--normalize", "--delete", "--peak", "-1", "--output", "json", source)
        records = json.loads(result.stdout)
        assert len(records) == 1
        output = Path(str(records[0]["path"]))
        assert output.parent == source.parent
        assert output.suffix.lower() in {".aif", ".aiff"}
        assert output.is_file()
        assert not source.exists()
        assert records[0]["peakDbfs"] == -1.0
        assert records[0]["status"] == "analyzed"
        cached = self.database_row(output)
        assert cached["file_size"] == output.stat().st_size
        with closing(sqlite3.connect(self.database)) as connection, connection:
            count = connection.execute(
                "SELECT count(*) FROM file_analysis WHERE file_path = ?", (str(source),)
            ).fetchone()
        assert count == (0,)
        restarted = self.analyze(output)[0]
        assert restarted["status"] == "cached"
        assert restarted["peakDbfs"] == -1.0
        reanalyzed = self.analyze(output, refresh=True)[0]
        assert reanalyzed["status"] == "analyzed"
        assert reanalyzed["peakDbfs"] == -1.0, "Decode the committed PCM rather than trust the writer's cached result"
        assert self.database_row(output)["file_size"] == output.stat().st_size
        assert list(self.audio.iterdir()) == [output], "No unfinished output files may remain"


class RunnerOptionContracts(unittest.TestCase):
    """Check runner aliases without launching an audio application or resolving executable paths."""

    def test_aliases_preserve_typed_paths_and_unittest_passthrough(self) -> None:
        """Only owned runner options are consumed, including when unittest arguments follow a terminator."""
        parser = build_parser()
        for passthrough in (["-v", "CliIntegration.test_help"], ["--", "-v", "-negative-test-name"]):
            short = parser.parse_known_args(
                ["-e", "CLI path", "-p", "plugin path", "-A", "artifact path", *passthrough]
            )
            long = parser.parse_known_args(
                [
                    "--cli",
                    "CLI path",
                    "--test-plugin",
                    "plugin path",
                    "--artifacts",
                    "artifact path",
                    *passthrough,
                ]
            )
            assert short == long
            assert short[0] == argparse.Namespace(
                cli=Path("CLI path"), test_plugin=Path("plugin path"), artifacts=Path("artifact path")
            )
            assert short[1] == passthrough


class PluginDiscoveryContracts(unittest.TestCase):
    """Find the test effect in the standalone build script's documented output directories."""

    def test_standalone_build_directories_are_discovered(self) -> None:
        """A clean checkout needs neither the legacy build directory nor an explicit bundle override."""
        for profile in ["Release", "Debug"]:
            with (
                self.subTest(profile=profile),
                tempfile.TemporaryDirectory(prefix="audiobatch-plugin-discovery-") as name,
            ):
                root = Path(name).resolve()
                bundle = (
                    root
                    / f"build/test-plugin-{profile.lower()}/test-plugin/AudioBatchTestPlugin_artefacts"
                    / profile
                    / "VST3/AudioBatch Test MS.vst3"
                )
                bundle.mkdir(parents=True)
                case = CliIntegration("test_process_matches_independent_plugin_outputs")
                case.root = root
                case.storage = root / "storage"
                # The instance attributes shadow the class-wide paths for this isolated discovery case.
                case.executable = root / "audiobatch-rs"  # ty: ignore[invalid-attribute-access]
                case.test_plugin = None  # ty: ignore[invalid-attribute-access]
                with patch(f"{__name__}.FIXTURES", root / "fixtures"), patch.dict(os.environ, {}, clear=True):
                    preset = case.plugin_preset()
                assert isinstance(preset, Path)
                contents = json.loads(preset.read_text(encoding="utf-8"))
                assert contents["slots"][0]["plugin"]["bundle"] == str(bundle)


def with_number(data: bytes, offset: int, layout: str, value: int) -> bytes:
    """Return the bytes of a file with one header number replaced."""
    number = struct.pack(layout, value)
    return data[:offset] + number + data[offset + len(number) :]


def flac_frame_offset(data: bytes, number: int) -> int:
    """Find a FLAC frame with a number below 128, which its header stores in one byte."""
    first = data.index(b"\xff\xf8")
    offset = first
    while data[offset + 2] != data[first + 2] or data[offset + 4] != number:
        offset = data.index(b"\xff\xf8", offset + 1)
    return offset


def syncsafe(value: int) -> bytes:
    """Encode an ID3v2.4 syncsafe integer."""
    return bytes((value >> shift) & 0x7F for shift in (21, 14, 7, 0))


def id3v24_tag(frames: list[tuple[bytes, int, bytes]]) -> bytes:
    """Encode an ID3v2.4 tag from raw frames, including frames a tag writer would refuse."""
    body = b"".join(
        frame_id + syncsafe(len(data)) + bytes((0, format_flags)) + data for frame_id, format_flags, data in frames
    )
    return b"ID3\x04\x00\x00" + syncsafe(len(body)) + body


def id3v23_tag(frames: list[tuple[bytes, int, bytes]]) -> bytes:
    """Encode an ID3v2.3 tag from raw frames, whose frame sizes are plain big-endian numbers."""
    body = b"".join(
        frame_id + struct.pack(">I", len(data)) + bytes((0, format_flags)) + data
        for frame_id, format_flags, data in frames
    )
    return b"ID3\x03\x00\x00" + syncsafe(len(body)) + body


def id3v24_frame_ids(tag: bytes) -> list[str]:
    """Return the ids of the frames in an ID3v2.4 tag, in the order they are written."""
    identifiers = []
    position = 10
    while position + 10 <= len(tag) and tag[position]:
        size = sum(byte << shift for byte, shift in zip(tag[position + 4 : position + 8], (21, 14, 7, 0), strict=True))
        identifiers.append(tag[position : position + 4].decode("latin-1"))
        position += 10 + size
    return identifiers


def id3v24_texts(tag: bytes) -> dict[str, str]:
    """Return the texts of the text frames in an ID3v2.4 tag, exactly as they are written."""
    encodings = ("latin-1", "utf-16", "utf-16-be", "utf-8")
    texts = {}
    position = 10
    while position + 10 <= len(tag) and tag[position]:
        size = sum(byte << shift for byte, shift in zip(tag[position + 4 : position + 8], (21, 14, 7, 0), strict=True))
        body = tag[position + 10 : position + 10 + size]
        if tag[position : position + 1] == b"T":
            texts[tag[position : position + 4].decode()] = body[1:].decode(encodings[body[0]]).rstrip("\0")
        position += 10 + size
    return texts


def without_id3(data: bytes) -> bytes:
    """Return MP3 bytes after a leading ID3v2 tag."""
    if not data.startswith(b"ID3"):
        return data
    size = 0
    for byte in data[6:10]:
        size = (size << 7) | byte
    return data[10 + size :]


def build_parser() -> argparse.ArgumentParser:
    """Describe runner options separately from the unittest arguments passed through unchanged."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("-e", "--cli", type=Path, required=True, help="Built C++ or Rust CLI executable")
    parser.add_argument("-p", "--test-plugin", type=Path, help="Built AudioBatch Test MS VST3 bundle")
    parser.add_argument("-A", "--artifacts", type=Path, help="Keep per-case diagnostics after a failure")
    return parser


def main() -> int:
    """Configure one executable and run the portable process-contract suite."""
    arguments, test_arguments = build_parser().parse_known_args()
    CliIntegration.executable = arguments.cli.resolve(strict=True)
    CliIntegration.test_plugin = arguments.test_plugin.resolve(strict=True) if arguments.test_plugin else None
    CliIntegration.artifacts = arguments.artifacts.resolve() if arguments.artifacts else None
    program = unittest.main(argv=[sys.argv[0], *test_arguments], verbosity=2, exit=False)
    return 0 if program.result.wasSuccessful() else 1


if __name__ == "__main__":
    sys.exit(main())
