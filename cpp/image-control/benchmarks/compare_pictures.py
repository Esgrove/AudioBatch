# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy", "pillow"]
# ///
"""
Compare two pictures that ImageControlRenderBenchmark wrote with --picture, such as those of two graphics backends.

Both need the same workload, size, scale, mode, and frame counts.
The result lists how far the 8-bit channels are apart,
and exits with 1 when more than the --outliers share of the pixels is further apart than --tolerance.
OpenGL counts rows from the bottom and Direct3D from the top, so they halve textures and add the display noise
from opposite edges, which moves a few pixels on steep edges further apart.
Use it on one computer to check that a new backend draws the same picture. It is not a test, and CI does not run it.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

import numpy as np
from PIL import Image


def load(path: Path) -> np.ndarray:
    """Read a picture as signed RGB channels, so that differences keep their sign."""
    with Image.open(path) as picture:
        return np.asarray(picture.convert("RGB"), dtype=np.int16)


def main() -> int:
    """Compare the pictures and print the differences."""
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("first", type=Path, help="PNG of the first backend")
    parser.add_argument("second", type=Path, help="PNG of the second backend")
    parser.add_argument("-t", "--tolerance", type=int, default=2, help="largest accepted channel difference")
    parser.add_argument(
        "-o", "--outliers", type=float, default=0.0002, help="largest accepted share of pixels beyond the tolerance"
    )
    options = parser.parse_args()

    first, second = load(options.first), load(options.second)
    if first.shape != second.shape:
        sys.stderr.write(f"The pictures differ in size: {first.shape[1::-1]} and {second.shape[1::-1]}\n")
        return 1
    difference = np.abs(first - second)
    largest = int(difference.max())
    row, column = np.unravel_index(int(difference.max(axis=2).argmax()), difference.shape[:2])
    counts = np.bincount(difference.max(axis=2).ravel())
    outliers = float((difference.max(axis=2) > options.tolerance).mean())
    sys.stdout.write(
        f"Largest difference {largest} of 255 at x {column}, y {row}, mean {difference.mean():.4f}, "
        f"signed mean {(second - first).mean():+.4f}\n"
        f"Share of pixels beyond {options.tolerance}: {outliers:.6f}\n"
        f"Pixels by difference: {', '.join(f'{value}: {count}' for value, count in enumerate(counts) if count)}\n"
        f"Mean brightness {first.mean():.2f} and {second.mean():.2f}\n"
    )
    return 0 if outliers <= options.outliers else 1


if __name__ == "__main__":
    sys.exit(main())
