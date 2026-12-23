use exact_apple_tool::{root, run, simulator::simctl, Failure, Result};
use std::{fs, path::Path};

pub fn observe(device: &str, out: &Path, swift: &str, prefix: &str) -> Result<String> {
    let source = root().join("apple/tool/tests");
    let project = out.join("Observe.xcodeproj");
    let scheme = "xcshareddata/xcschemes/Observe.xcscheme";
    fs::create_dir_all(project.join(scheme).parent().unwrap())
        .map_err(|error| error.to_string())?;
    for name in ["project.pbxproj", scheme] {
        fs::copy(
            source.join("dialog_access/Observe.xcodeproj").join(name),
            project.join(name),
        )
        .map_err(|error| error.to_string())?;
    }
    fs::write(out.join("Observe.swift"), swift).map_err(|error| error.to_string())?;
    let args = [
        "-project".into(),
        project.display().to_string(),
        "-scheme".into(),
        "Observe".into(),
        "-derivedDataPath".into(),
        out.join("build").display().to_string(),
        "-jobs".into(),
        "8".into(),
        "-parallel-testing-enabled".into(),
        "NO".into(),
        "ARCHS=arm64".into(),
        "TARGETED_DEVICE_FAMILY=1,2".into(),
        "CODE_SIGNING_ALLOWED=NO".into(),
        "-destination".into(),
        format!("id={device}"),
    ];
    run(
        "xcodebuild",
        &[&args[..], &["-quiet".into(), "build-for-testing".into()]].concat(),
    )?;
    let output = run(
        "xcodebuild",
        &[&args[..], &["test-without-building".into()]].concat(),
    );
    let log = match &output {
        Ok(log) => log,
        Err(Failure::Internal(log)) => log,
        Err(error) => return Err(error.to_string().into()),
    };
    for line in log
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with(prefix))
    {
        eprintln!("{line}");
    }
    output
}

pub fn install(device: &str, bundle: &Path) -> Result<()> {
    simctl(&[
        "install",
        device,
        bundle.to_str().ok_or("bundle path is not UTF-8")?,
    ])?;
    Ok(())
}
