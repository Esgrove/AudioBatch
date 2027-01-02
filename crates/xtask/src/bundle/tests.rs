//! Native layout, build-planning, and isolated artifact contract tests.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::{
    Architecture, BuildContext, FormatSelection, IMAGE_CONTROL, MS_CONTROL, PluginFormat, build_commands, package,
    package_version, products,
};
use crate::cargo::Distribution;
use crate::options::{BuildType, PluginSelection};
use crate::paths::{Platform, Project, slashed};
use crate::session::Session;

/// Creates a representative native context without changing environment variables or production storage.
fn context(directory: &Path, platform: Platform, build_type: BuildType) -> BuildContext {
    BuildContext {
        product: IMAGE_CONTROL,
        workspace: directory.join("workspace with spaces"),
        target: directory.join("artifacts with spaces"),
        version: "0.1.0".into(),
        platform,
        architecture: Architecture::Arm64,
        build_type,
        distribution: None,
    }
}

/// Creates a nonempty fake artifact. Packaging tests copy bytes rather than loading a plugin.
fn write_artifact(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("artifact parent")).expect("create artifact directory");
    std::fs::write(path, bytes).expect("write artifact");
}

/// Creates exactly the sibling `CMake` output and matching cache expected by the real validator.
fn write_audio_unit(context: &BuildContext) {
    write_artifact(&context.static_library(), b"rust static archive");
    let cache = format!(
        "CMAKE_BUILD_TYPE:STRING={}\nCMAKE_OSX_ARCHITECTURES:STRING={}\n\
         CMAKE_OSX_DEPLOYMENT_TARGET:STRING=15.0\nIMAGE_CONTROL_AU_PRODUCT:STRING={}\n\
         IMAGE_CONTROL_RUST_LIBRARY:FILEPATH={}\n\
         IMAGE_CONTROL_VERSION:STRING={}\n",
        context.build_type.cmake_name(),
        context.architecture.cmake_name(),
        context.product.audio_unit,
        context.static_library().display(),
        context.version
    );
    write_artifact(&context.au_build().join("CMakeCache.txt"), cache.as_bytes());
    let bundle = context.au_bundle();
    write_artifact(&bundle.join("Contents/Info.plist"), b"native AU metadata");
    let executable = context
        .executable(&bundle, PluginFormat::AudioUnit)
        .expect("AU executable");
    write_artifact(&executable, b"native AU executable");
    let older = SystemTime::now()
        .checked_sub(Duration::from_secs(120))
        .expect("older timestamp");
    std::fs::File::options()
        .write(true)
        .open(context.static_library())
        .expect("archive")
        .set_times(std::fs::FileTimes::new().set_modified(older))
        .expect("set archive timestamp");
}

/// All expands to supported formats and an explicit AU is never silently omitted on Windows.
#[test]
fn format_selection_is_platform_specific() {
    let all = |platform| FormatSelection::All.formats(platform);
    assert_eq!(
        all(Platform::MacOs).expect("macOS formats"),
        [PluginFormat::Vst3, PluginFormat::Clap, PluginFormat::AudioUnit]
    );
    assert_eq!(
        all(Platform::Windows).expect("Windows formats"),
        [PluginFormat::Vst3, PluginFormat::Clap]
    );
    assert!(all(Platform::Other).is_err());
    assert!(FormatSelection::Au.formats(Platform::Windows).is_err());
    for selection in [FormatSelection::Vst3, FormatSelection::Clap, FormatSelection::Au] {
        assert_eq!(selection.formats(Platform::MacOs).expect("one format").len(), 1);
    }
}

/// The version of the package counts, not the ones of its dependencies.
#[test]
fn the_plugin_manifest_states_the_version() {
    let manifest = "[package]\nname = \"a\"\nversion = \"0.2.0\"\n\n[dependencies]\nb = { version = \"9\" }\n";
    assert_eq!(package_version(manifest), Some("0.2.0"));
    assert_eq!(package_version("[package]\nversion.workspace = true\n"), None);
    let project = Project::native(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    for product in products(PluginSelection::All) {
        let context = BuildContext::new(&project, product, BuildType::Debug).expect("the plugin has a manifest");
        assert!(context.version.split('.').count() >= 3, "{}", context.version);
    }
}

/// The second plugin builds its own package and Audio Unit, and keeps its own names.
#[test]
fn ms_control_has_its_own_identity() {
    assert_eq!(products(PluginSelection::MsControl).collect::<Vec<_>>(), [MS_CONTROL]);
    let formats = FormatSelection::All.formats(Platform::MacOs).expect("formats");
    let directory = tempfile::tempdir().expect("temporary directory");
    let context = BuildContext {
        product: MS_CONTROL,
        ..context(directory.path(), Platform::MacOs, BuildType::Debug)
    };
    let commands = build_commands(&context, &formats);
    assert_eq!(commands.len(), 3);
    assert!(commands[0].args.contains(&"ms-control-plugin-rs".to_owned()));
    assert!(
        commands[1]
            .args
            .contains(&"-DIMAGE_CONTROL_AU_PRODUCT=ms-control".to_owned())
    );
    assert_eq!(
        context.au_bundle(),
        context.target.join("ms-control-au/arm64/debug/MS Control RS.component")
    );
    assert_eq!(
        context.dynamic_library(),
        context.target.join("debug/libms_control_plugin_rs.dylib")
    );
    write_artifact(&context.dynamic_library(), b"library");
    for (format, bundle_name, identifier) in [
        (PluginFormat::Vst3, "MS Control RS.vst3", "com.esgrove.mscontrol-rs"),
        (
            PluginFormat::Clap,
            "MS Control RS.clap",
            "com.esgrove.mscontrol-rs.clap",
        ),
    ] {
        let bundle = package::package(&context, format).expect("package");
        assert_eq!(bundle, context.target.join("bundled-debug").join(bundle_name));
        assert!(bundle.join("Contents/MacOS/MS Control RS").is_file());
        let plist = std::fs::read_to_string(bundle.join("Contents/Info.plist")).expect("Info.plist");
        assert!(plist.contains(&format!("<key>CFBundleIdentifier</key><string>{identifier}</string>")));
        assert!(plist.contains("<key>CFBundleName</key><string>MS Control RS</string>"));
    }
}

/// Both macOS dynamic formats retain their conventional bundle layout and separate public paths.
#[test]
fn macos_bundle_paths_are_exact() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let context = context(directory.path(), Platform::MacOs, BuildType::Release);
    for format in [PluginFormat::Vst3, PluginFormat::Clap, PluginFormat::AudioUnit] {
        let bundle = context.bundle(format);
        assert_eq!(
            bundle,
            context
                .target
                .join("bundled")
                .join(format!("ImageControl RS.{}", format.extension()))
        );
        assert_eq!(
            context.executable(&bundle, format).expect("macOS executable"),
            bundle.join("Contents/MacOS/ImageControl RS")
        );
    }
    assert_eq!(
        context.dynamic_library(),
        context.target.join("release/libimage_control_plugin_rs.dylib")
    );
    assert_eq!(
        context.static_library(),
        context.target.join("release/libimage_control_plugin_rs.a")
    );
}

/// Windows CLAP is a single file while VST3 preserves its architecture-specific executable directory.
#[test]
fn windows_bundle_paths_cover_both_architectures() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let mut context = context(directory.path(), Platform::Windows, BuildType::Debug);
    assert_eq!(
        context.dynamic_library(),
        context.target.join("debug/image_control_plugin_rs.dll")
    );
    for (architecture, folder) in [(Architecture::Arm64, "arm64-win"), (Architecture::X86_64, "x86_64-win")] {
        context.architecture = architecture;
        let vst3 = context.bundle(PluginFormat::Vst3);
        assert_eq!(
            context.executable(&vst3, PluginFormat::Vst3).expect("VST3 executable"),
            vst3.join("Contents").join(folder).join("ImageControl RS.vst3")
        );
        let clap = context.bundle(PluginFormat::Clap);
        assert_eq!(
            context.executable(&clap, PluginFormat::Clap).expect("CLAP executable"),
            clap
        );
        assert!(context.executable(&clap, PluginFormat::AudioUnit).is_err());
    }
}

/// Packaging existing artifacts plans no compilation, and copies them without loading them.
#[test]
fn no_build_never_compiles() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let context = context(directory.path(), Platform::MacOs, BuildType::Release);
    let project = Project::native(directory.path().to_owned());
    let session = Session::recording(&project, 1);
    let bundles = super::run(&session, &context, FormatSelection::All, true).expect("the packages");
    let formats = [PluginFormat::Vst3, PluginFormat::Clap, PluginFormat::AudioUnit];
    assert_eq!(bundles, formats.map(|format| context.bundle(format)));
    assert_eq!(session.recorded(), Vec::<String>::new());
}

/// AU configuration receives absolute archive paths, package version, native architecture, and matching profiles.
#[test]
fn au_commands_match_the_rust_build_and_sibling_cmake_contract() {
    let directory = tempfile::tempdir().expect("temporary directory");
    for build_type in [BuildType::Debug, BuildType::Release] {
        let context = context(directory.path(), Platform::MacOs, build_type);
        let formats = FormatSelection::All.formats(Platform::MacOs).expect("formats");
        let [cargo, configure, build] = &build_commands(&context, &formats)[..] else {
            panic!("expected a Cargo build and two CMake commands");
        };
        assert_eq!(cargo.program, "cargo");
        assert_eq!(cargo.cwd, context.workspace);
        assert_eq!(
            cargo.args.contains(&"--release".to_owned()),
            build_type == BuildType::Release
        );
        assert_eq!(PathBuf::from(&cargo.env_set["CARGO_TARGET_DIR"]), context.target);
        assert_eq!(cargo.env_set["MACOSX_DEPLOYMENT_TARGET"], "15.0");
        for required in [
            slashed(&context.au_source()),
            slashed(&context.au_build()),
            format!("-DCMAKE_BUILD_TYPE={}", build_type.cmake_name()),
            "-DCMAKE_OSX_ARCHITECTURES=arm64".to_owned(),
            "-DCMAKE_OSX_DEPLOYMENT_TARGET=15.0".to_owned(),
            "-DIMAGE_CONTROL_VERSION=0.1.0".to_owned(),
            "-DIMAGE_CONTROL_AU_BUILD_TESTS=ON".to_owned(),
            "-DIMAGE_CONTROL_AU_PRODUCT=image-control".to_owned(),
            format!("-DIMAGE_CONTROL_RUST_LIBRARY={}", context.static_library().display()),
        ] {
            assert!(configure.args.contains(&required), "missing CMake argument: {required}");
        }
        assert_eq!(
            build.args,
            [
                "--build",
                &slashed(&context.au_build()),
                "--config",
                build_type.cmake_name(),
                "--target",
                "ImageControlRSAUFinalize"
            ]
        );
    }
}

/// The build for the installers never uses or replaces the artifacts of a local Release build.
#[test]
fn the_distribution_has_its_own_baseline_and_directories() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let context = BuildContext {
        distribution: Some(Distribution::new(Platform::MacOs).expect("macOS has installers")),
        ..context(directory.path(), Platform::MacOs, BuildType::Release)
    };
    let formats = FormatSelection::All.formats(Platform::MacOs).expect("formats");
    let [cargo, configure, _] = &build_commands(&context, &formats)[..] else {
        panic!("expected a Cargo build and two CMake commands");
    };
    assert!(
        cargo
            .args
            .ends_with(&["--profile", "dist", "--target", "aarch64-apple-darwin"].map(str::to_owned))
    );
    assert!(!cargo.args.contains(&"--release".to_owned()));
    assert_eq!(cargo.env_set["CARGO_ENCODED_RUSTFLAGS"], "-C\x1ftarget-cpu=apple-m1");
    // Joined by component, because the argument is compared as text with the separators of the host.
    let archive = context
        .target
        .join("aarch64-apple-darwin")
        .join("dist")
        .join("libimage_control_plugin_rs.a");
    for required in [
        format!("-DIMAGE_CONTROL_RUST_LIBRARY={}", archive.display()),
        "-DIMAGE_CONTROL_AU_BUILD_TESTS=OFF".to_owned(),
        "-DCMAKE_BUILD_TYPE=Release".to_owned(),
    ] {
        assert!(configure.args.contains(&required), "missing CMake argument: {required}");
    }
    assert_eq!(context.au_build(), context.target.join("image-control-au/arm64/dist"));
    assert_eq!(
        context.bundle(PluginFormat::Clap),
        context.target.join("bundled-dist/ImageControl RS.clap")
    );
}

/// VST3 and CLAP builds never invoke `CMake` on either supported platform.
#[test]
fn dynamic_only_builds_do_not_plan_cmake() {
    let directory = tempfile::tempdir().expect("temporary directory");
    for platform in [Platform::MacOs, Platform::Windows] {
        let context = context(directory.path(), platform, BuildType::Debug);
        let commands = build_commands(&context, &[PluginFormat::Vst3, PluginFormat::Clap]);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].program, "cargo");
    }
}

/// A missing requested profile cannot fall back to another profile or to a stale public bundle.
#[test]
fn missing_profile_artifacts_fail_without_touching_public_packages() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let debug = context(directory.path(), Platform::MacOs, BuildType::Debug);
    let release = context(directory.path(), Platform::MacOs, BuildType::Release);
    write_artifact(&debug.dynamic_library(), b"debug library");
    let old_package = release
        .bundle(PluginFormat::Clap)
        .join("Contents/MacOS/ImageControl RS");
    write_artifact(&old_package, b"previous release");
    assert!(package::validate_inputs(&release, &[PluginFormat::Clap]).is_err());
    assert_eq!(
        std::fs::read(old_package).expect("previous package"),
        b"previous release"
    );
    assert!(package::validate_inputs(&debug, &[PluginFormat::Clap]).is_ok());
    write_artifact(&release.dynamic_library(), b"");
    assert!(package::validate_inputs(&release, &[PluginFormat::Clap]).is_err());
}

/// macOS VST3 and CLAP package identical library bytes with stable, distinct bundle identities.
#[test]
fn macos_dynamic_packages_use_shared_library_and_clean_metadata() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let context = context(directory.path(), Platform::MacOs, BuildType::Debug);
    write_artifact(&context.dynamic_library(), b"shared cdylib with both entry points");
    let formats = [PluginFormat::Vst3, PluginFormat::Clap];
    package::validate_inputs(&context, &formats).expect("source artifacts");
    for format in formats {
        let stale = context.bundle(format).join("Contents/_CodeSignature/CodeResources");
        write_artifact(&stale, b"stale signature");
        let bundle = package::package(&context, format).expect("package dynamic library");
        assert_eq!(
            std::fs::read(context.executable(&bundle, format).expect("executable")).expect("packaged executable"),
            b"shared cdylib with both entry points"
        );
        assert!(!stale.exists());
        let plist = std::fs::read_to_string(bundle.join("Contents/Info.plist")).expect("Info.plist");
        let identifier = if format == PluginFormat::Clap {
            "com.esgrove.imagecontrol-rs-own.clap"
        } else {
            "com.esgrove.imagecontrol-rs-own"
        };
        assert!(plist.contains(&format!("<key>CFBundleIdentifier</key><string>{identifier}</string>")));
        assert!(plist.contains("<key>CFBundleExecutable</key><string>ImageControl RS</string>"));
        assert!(plist.contains("<key>CFBundleVersion</key><string>0.1.0</string>"));
    }
}

/// A Windows CLAP package is an ordinary file, including when replacing an obsolete directory layout.
#[test]
fn windows_clap_is_a_single_file() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let context = context(directory.path(), Platform::Windows, BuildType::Release);
    write_artifact(&context.dynamic_library(), b"Windows cdylib");
    write_artifact(&context.bundle(PluginFormat::Clap).join("obsolete layout"), b"obsolete");
    package::validate_inputs(&context, &[PluginFormat::Clap]).expect("source artifacts");
    let bundle = package::package(&context, PluginFormat::Clap).expect("CLAP package");
    assert!(bundle.is_file());
    assert_eq!(std::fs::read(bundle).expect("CLAP bytes"), b"Windows cdylib");
}

/// Audio Unit selection uses only the static archive and matching native wrapper, not the cdylib.
#[test]
fn audio_unit_copies_complete_native_bundle_without_signature_resources() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let context = context(directory.path(), Platform::MacOs, BuildType::Release);
    write_audio_unit(&context);
    let source = context.au_bundle();
    write_artifact(&source.join("Contents/Resources/custom resource"), b"AU resource");
    write_artifact(
        &source.join("Contents/_CodeSignature/CodeResources"),
        b"build-tree signature",
    );
    assert!(!context.dynamic_library().exists());
    package::validate_inputs(&context, &[PluginFormat::AudioUnit]).expect("AU artifacts");
    let bundle = package::package(&context, PluginFormat::AudioUnit).expect("AU package");
    assert_eq!(
        std::fs::read(bundle.join("Contents/Info.plist")).expect("AU metadata"),
        b"native AU metadata"
    );
    assert_eq!(
        std::fs::read(bundle.join("Contents/Resources/custom resource")).expect("AU resource"),
        b"AU resource"
    );
    assert!(!bundle.join("Contents/_CodeSignature").exists());
}

/// The AU cache cannot redirect a no-build invocation to another profile, version, architecture, or archive.
#[test]
fn stale_au_configuration_is_rejected() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let context = context(directory.path(), Platform::MacOs, BuildType::Release);
    write_audio_unit(&context);
    let cache_path = context.au_build().join("CMakeCache.txt");
    let original = std::fs::read_to_string(&cache_path).expect("CMake cache");
    // The archive path uses the platform separator, so both spellings come from the context instead of literals.
    let valid_library = context.static_library().display().to_string();
    let stale_library = context
        .target
        .join("debug")
        .join("libimage_control_plugin_rs.a")
        .display()
        .to_string();
    for (valid, stale) in [
        ("CMAKE_BUILD_TYPE:STRING=Release", "CMAKE_BUILD_TYPE:STRING=Debug"),
        (
            "CMAKE_OSX_ARCHITECTURES:STRING=arm64",
            "CMAKE_OSX_ARCHITECTURES:STRING=x86_64",
        ),
        (
            "CMAKE_OSX_DEPLOYMENT_TARGET:STRING=15.0",
            "CMAKE_OSX_DEPLOYMENT_TARGET:STRING=14.0",
        ),
        (
            "IMAGE_CONTROL_VERSION:STRING=0.1.0",
            "IMAGE_CONTROL_VERSION:STRING=9.9.9",
        ),
        (valid_library.as_str(), stale_library.as_str()),
    ] {
        std::fs::write(&cache_path, original.replace(valid, stale)).expect("stale CMake cache");
        assert!(
            package::validate_inputs(&context, &[PluginFormat::AudioUnit]).is_err(),
            "accepted stale cache: {stale}"
        );
    }
}

/// A recently compiled static archive requires rebuilding its wrapper before it can be packaged.
#[test]
fn au_older_than_its_archive_is_rejected() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let context = context(directory.path(), Platform::MacOs, BuildType::Debug);
    write_audio_unit(&context);
    let executable = context
        .executable(&context.au_bundle(), PluginFormat::AudioUnit)
        .expect("AU executable");
    let old = SystemTime::now()
        .checked_sub(Duration::from_secs(240))
        .expect("old timestamp");
    std::fs::File::options()
        .write(true)
        .open(executable)
        .expect("AU executable")
        .set_times(std::fs::FileTimes::new().set_modified(old))
        .expect("old AU timestamp");
    assert!(package::validate_inputs(&context, &[PluginFormat::AudioUnit]).is_err());
}

/// A release AU invocation never searches a complete debug AU build or stale bundled component.
#[test]
fn au_missing_profile_does_not_fall_back_to_debug_or_bundled_component() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let debug = context(directory.path(), Platform::MacOs, BuildType::Debug);
    write_audio_unit(&debug);
    let release = context(directory.path(), Platform::MacOs, BuildType::Release);
    assert_ne!(debug.au_build(), release.au_build());
    write_artifact(&release.static_library(), b"release archive");
    write_artifact(
        &release.bundle(PluginFormat::AudioUnit).join("Contents/Info.plist"),
        b"stale packaged AU",
    );
    assert!(package::validate_inputs(&release, &[PluginFormat::AudioUnit]).is_err());
    assert!(package::validate_inputs(&debug, &[PluginFormat::AudioUnit]).is_ok());
}

/// Failure to copy an invalid native bundle leaves the previously published package untouched.
#[test]
fn failed_staging_does_not_replace_existing_package() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let context = context(directory.path(), Platform::MacOs, BuildType::Debug);
    let old = context.bundle(PluginFormat::AudioUnit).join("previous contents");
    write_artifact(&old, b"previous package");
    assert!(package::package(&context, PluginFormat::AudioUnit).is_err());
    assert_eq!(std::fs::read(old).expect("previous package"), b"previous package");
}
