//! 対話形式でポータブル Python 環境を作成するウィザード。

use anyhow::{bail, Context, Result};
use dialoguer::{theme::ColorfulTheme, Confirm, Input, MultiSelect, Select};
use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::config::{
    ArchiveFormat, ArchiveSection, BuildConfig, BundleSection, DependenciesSection, DependencyMode,
    PythonSection, WrapperSection,
};

const DEFAULT_BUNDLE_NAME: &str = "Python";
const DEFAULT_OUTPUT_DIR: &str = "./dist";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetOsChoice {
    Windows,
    Linux,
    Macos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CpuChoice {
    X86_64,
    Aarch64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Preset {
    Base,
    Automation,
    DataScience,
    WebServer,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OptionalFeature {
    Notebook,
    Streamlit,
    MeasurementTools,
    DevTools,
    GuiTools,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdditionalPackagesMode {
    RequirementsTxt,
    DirectInput,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    FolderOnly,
    Zip,
}

pub async fn run(output: PathBuf) -> Result<()> {
    let theme = ColorfulTheme::default();

    let bundle_name: String = Input::with_theme(&theme)
        .with_prompt("Bundle name")
        .default(DEFAULT_BUNDLE_NAME.to_string())
        .interact_text()?;

    let target_os = select_target_os(&theme)?;
    let cpu = select_cpu(&theme, target_os)?;
    let target = target_triple(target_os, cpu)?;

    let python_line = select_python_line(&theme)?;
    let preset = select_preset(&theme)?;
    let optional_features = select_optional_features(&theme)?;
    let additional_mode = select_additional_packages_mode(&theme)?;

    let mut requirements = package_requirements(preset, &optional_features);
    let requirements_file = match additional_mode {
        AdditionalPackagesMode::RequirementsTxt => {
            let path: String = Input::with_theme(&theme)
                .with_prompt("requirements.txt path")
                .default("requirements.txt".to_string())
                .interact_text()?;
            Some(PathBuf::from(path))
        }
        AdditionalPackagesMode::DirectInput => {
            requirements.extend(read_direct_requirements(&theme)?);
            None
        }
        AdditionalPackagesMode::Skip => None,
    };

    let output_format = select_output_format(&theme)?;

    println!("Resolving latest Python {python_line}.x for {target}...");
    let python_version = crate::pbs::resolve_latest_python_version(python_line, &target).await?;

    let cfg = build_config(
        bundle_name,
        target,
        python_version,
        requirements,
        requirements_file,
        output_format,
    );
    cfg.validate()?;

    print_summary(&cfg, &output);

    if !Confirm::with_theme(&theme)
        .with_prompt("Create this config and start build?")
        .default(true)
        .interact()?
    {
        bail!("wizard cancelled");
    }

    if output.exists()
        && !Confirm::with_theme(&theme)
            .with_prompt(format!("{} already exists. Overwrite?", output.display()))
            .default(false)
            .interact()?
    {
        bail!("{} already exists", output.display());
    }

    let toml = toml::to_string_pretty(&cfg).context("設定の TOML 変換に失敗")?;
    std::fs::write(&output, toml)
        .with_context(|| format!("設定ファイルの書き出しに失敗: {}", output.display()))?;
    tracing::info!("設定を書き出しました: {}", output.display());

    crate::pbs::build_bundle(cfg, false).await
}

fn select_target_os(theme: &ColorfulTheme) -> Result<TargetOsChoice> {
    let choices = ["Windows", "Linux", "macOS"];
    let selected = Select::with_theme(theme)
        .with_prompt("Target OS")
        .items(choices)
        .default(0)
        .interact()?;
    Ok(match selected {
        0 => TargetOsChoice::Windows,
        1 => TargetOsChoice::Linux,
        _ => TargetOsChoice::Macos,
    })
}

fn select_cpu(theme: &ColorfulTheme, os: TargetOsChoice) -> Result<CpuChoice> {
    let choices: &[&str] = if os == TargetOsChoice::Windows {
        &["x86_64"]
    } else {
        &["x86_64", "aarch64"]
    };
    let selected = Select::with_theme(theme)
        .with_prompt("CPU architecture")
        .items(choices)
        .default(0)
        .interact()?;
    Ok(match choices[selected] {
        "x86_64" => CpuChoice::X86_64,
        _ => CpuChoice::Aarch64,
    })
}

fn select_python_line(theme: &ColorfulTheme) -> Result<&'static str> {
    let choices = ["3.10 latest", "3.11 latest", "3.12 latest"];
    let selected = Select::with_theme(theme)
        .with_prompt("Python version line")
        .items(choices)
        .default(2)
        .interact()?;
    Ok(match selected {
        0 => "3.10",
        1 => "3.11",
        _ => "3.12",
    })
}

fn select_preset(theme: &ColorfulTheme) -> Result<Preset> {
    let choices = ["Base", "Automation", "DataScience", "WebServer", "Custom"];
    let selected = Select::with_theme(theme)
        .with_prompt("Preset")
        .items(choices)
        .default(0)
        .interact()?;
    Ok(match selected {
        0 => Preset::Base,
        1 => Preset::Automation,
        2 => Preset::DataScience,
        3 => Preset::WebServer,
        _ => Preset::Custom,
    })
}

fn select_optional_features(theme: &ColorfulTheme) -> Result<Vec<OptionalFeature>> {
    let choices = [
        "Notebook",
        "Streamlit",
        "Measurement tools",
        "Dev tools",
        "GUI tools",
    ];
    let selected = MultiSelect::with_theme(theme)
        .with_prompt("Optional features")
        .items(choices)
        .interact()?;
    Ok(selected
        .into_iter()
        .map(|i| match i {
            0 => OptionalFeature::Notebook,
            1 => OptionalFeature::Streamlit,
            2 => OptionalFeature::MeasurementTools,
            3 => OptionalFeature::DevTools,
            _ => OptionalFeature::GuiTools,
        })
        .collect())
}

fn select_additional_packages_mode(theme: &ColorfulTheme) -> Result<AdditionalPackagesMode> {
    let choices = ["requirements.txt", "direct input", "skip"];
    let selected = Select::with_theme(theme)
        .with_prompt("Additional packages")
        .items(choices)
        .default(2)
        .interact()?;
    Ok(match selected {
        0 => AdditionalPackagesMode::RequirementsTxt,
        1 => AdditionalPackagesMode::DirectInput,
        _ => AdditionalPackagesMode::Skip,
    })
}

fn read_direct_requirements(theme: &ColorfulTheme) -> Result<Vec<String>> {
    let mut requirements = Vec::new();
    loop {
        let line: String = Input::with_theme(theme)
            .with_prompt("Package requirement (blank to finish)")
            .allow_empty(true)
            .interact_text()?;
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        requirements.push(line.to_string());
    }
    Ok(requirements)
}

fn select_output_format(theme: &ColorfulTheme) -> Result<OutputFormat> {
    let choices = ["folder only", "zip"];
    let selected = Select::with_theme(theme)
        .with_prompt("Output format")
        .items(choices)
        .default(1)
        .interact()?;
    Ok(match selected {
        0 => OutputFormat::FolderOnly,
        _ => OutputFormat::Zip,
    })
}

fn build_config(
    bundle_name: String,
    target: String,
    python_version: String,
    requirements: Vec<String>,
    requirements_file: Option<PathBuf>,
    output_format: OutputFormat,
) -> BuildConfig {
    BuildConfig {
        bundle: BundleSection {
            name: bundle_name,
            output_dir: PathBuf::from(DEFAULT_OUTPUT_DIR),
        },
        python: PythonSection {
            version: python_version,
            target,
            release_tag: String::new(),
        },
        dependencies: DependenciesSection {
            mode: DependencyMode::Preinstall,
            requirements,
            requirements_file,
        },
        wrapper: WrapperSection {
            name: "python".to_string(),
            entry_script: None,
        },
        archive: ArchiveSection {
            format: match output_format {
                OutputFormat::FolderOnly => ArchiveFormat::None,
                OutputFormat::Zip => ArchiveFormat::Zip,
            },
        },
    }
}

fn print_summary(cfg: &BuildConfig, output: &PathBuf) {
    println!();
    println!("Summary");
    println!("  Config file: {}", output.display());
    println!("  Bundle name: {}", cfg.bundle.name);
    println!("  Output dir : {}", cfg.bundle.output_dir.display());
    println!("  Target     : {}", cfg.python.target);
    println!("  Python     : {}", cfg.python.version);
    println!("  Mode       : preinstall");
    println!("  Archive    : {:?}", cfg.archive.format);
    if cfg.dependencies.requirements.is_empty() && cfg.dependencies.requirements_file.is_none() {
        println!("  Packages   : none");
    } else {
        println!(
            "  Packages   : {} inline",
            cfg.dependencies.requirements.len()
        );
        if let Some(path) = &cfg.dependencies.requirements_file {
            println!("  Req file   : {}", path.display());
        }
    }
    println!();
}

fn package_requirements(preset: Preset, optional_features: &[OptionalFeature]) -> Vec<String> {
    let mut packages = BTreeSet::new();

    for package in preset_packages(preset) {
        packages.insert(package.to_string());
    }
    for feature in optional_features {
        for package in optional_feature_packages(*feature) {
            packages.insert(package.to_string());
        }
    }

    packages.into_iter().collect()
}

fn preset_packages(preset: Preset) -> &'static [&'static str] {
    match preset {
        Preset::Base | Preset::Custom => &[],
        Preset::Automation => &["requests", "beautifulsoup4", "lxml", "openpyxl", "pandas"],
        Preset::DataScience => &["numpy", "pandas", "scipy", "matplotlib", "scikit-learn"],
        Preset::WebServer => &["fastapi", "uvicorn[standard]", "requests"],
    }
}

fn optional_feature_packages(feature: OptionalFeature) -> &'static [&'static str] {
    match feature {
        OptionalFeature::Notebook => &["jupyterlab", "notebook", "ipykernel"],
        OptionalFeature::Streamlit => &["streamlit"],
        OptionalFeature::MeasurementTools => &["tqdm", "rich", "psutil"],
        OptionalFeature::DevTools => &["ipython", "pytest", "ruff"],
        OptionalFeature::GuiTools => &["pyside6"],
    }
}

fn target_triple(os: TargetOsChoice, cpu: CpuChoice) -> Result<String> {
    let target = match (os, cpu) {
        (TargetOsChoice::Windows, CpuChoice::X86_64) => "x86_64-pc-windows-msvc",
        (TargetOsChoice::Windows, CpuChoice::Aarch64) => {
            bail!("Windows aarch64 は初期対応外です")
        }
        (TargetOsChoice::Linux, CpuChoice::X86_64) => "x86_64-unknown-linux-gnu",
        (TargetOsChoice::Linux, CpuChoice::Aarch64) => "aarch64-unknown-linux-gnu",
        (TargetOsChoice::Macos, CpuChoice::X86_64) => "x86_64-apple-darwin",
        (TargetOsChoice::Macos, CpuChoice::Aarch64) => "aarch64-apple-darwin",
    };
    Ok(target.to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        build_config, package_requirements, target_triple, CpuChoice, OptionalFeature,
        OutputFormat, Preset, TargetOsChoice,
    };
    use crate::config::{ArchiveFormat, DependencyMode};

    #[test]
    fn maps_target_triples() {
        assert_eq!(
            target_triple(TargetOsChoice::Windows, CpuChoice::X86_64).unwrap(),
            "x86_64-pc-windows-msvc"
        );
        assert_eq!(
            target_triple(TargetOsChoice::Linux, CpuChoice::Aarch64).unwrap(),
            "aarch64-unknown-linux-gnu"
        );
        assert_eq!(
            target_triple(TargetOsChoice::Macos, CpuChoice::Aarch64).unwrap(),
            "aarch64-apple-darwin"
        );
    }

    #[test]
    fn rejects_windows_aarch64() {
        assert!(target_triple(TargetOsChoice::Windows, CpuChoice::Aarch64).is_err());
    }

    #[test]
    fn merges_and_deduplicates_packages() {
        let requirements = package_requirements(
            Preset::WebServer,
            &[
                OptionalFeature::MeasurementTools,
                OptionalFeature::Streamlit,
            ],
        );

        assert!(requirements.contains(&"fastapi".to_string()));
        assert!(requirements.contains(&"requests".to_string()));
        assert!(requirements.contains(&"streamlit".to_string()));
        assert_eq!(
            requirements
                .iter()
                .filter(|package| package.as_str() == "requests")
                .count(),
            1
        );
    }

    #[test]
    fn builds_preinstalled_config() {
        let cfg = build_config(
            "Python".to_string(),
            "x86_64-pc-windows-msvc".to_string(),
            "3.12.7".to_string(),
            vec!["requests".to_string()],
            None,
            OutputFormat::FolderOnly,
        );

        assert_eq!(cfg.bundle.name, "Python");
        assert_eq!(cfg.python.release_tag, "");
        assert_eq!(cfg.dependencies.mode, DependencyMode::Preinstall);
        assert_eq!(cfg.wrapper.name, "python");
        assert_eq!(cfg.wrapper.entry_script, None);
        assert_eq!(cfg.archive.format, ArchiveFormat::None);
    }
}
