//! 対話形式でポータブル Python 環境を作成するウィザード。

use anyhow::{bail, Context, Result};
use dialoguer::{theme::ColorfulTheme, Confirm, Input, MultiSelect, Select};
use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::config::{
    ArchiveFormat, ArchiveSection, BuildConfig, BundleSection, DependenciesSection, DependencyMode,
    PythonSection, WrapperSection,
};
use crate::i18n::{I18n, Language};

const DEFAULT_BUNDLE_NAME: &str = "Python";
const DEFAULT_OUTPUT_DIR: &str = "./dist";
const PYTHON_LINES: [&str; 6] = ["3.9", "3.10", "3.11", "3.12", "3.13", "3.14"];
const FREETHREADED_LINES: [&str; 2] = ["3.13", "3.14"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PythonSelection {
    line: &'static str,
    freethreaded: bool,
}

impl PythonSelection {
    fn label(self) -> String {
        if self.freethreaded {
            format!("{} latest (freethreaded, Advanced)", self.line)
        } else {
            format!("{} latest", self.line)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetPlatform {
    WindowsX86_64,
    LinuxX86_64,
    LinuxAarch64,
    MacosX86_64,
    MacosAarch64,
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
    let lang = select_language(&theme)?;
    let i18n = I18n::load(lang)?;

    let bundle_name: String = Input::with_theme(&theme)
        .with_prompt(i18n.tr("bundle_name.prompt"))
        .default(DEFAULT_BUNDLE_NAME.to_string())
        .interact_text()?;

    let target_platform = select_target_platform(&theme, &i18n)?;
    let target = target_triple(target_platform);

    let python = select_python(&theme, &i18n)?;
    let preset = select_preset(&theme, &i18n)?;
    let optional_features = select_optional_features(&theme, &i18n, python.freethreaded)?;
    confirm_freethreaded_notebook(&theme, &i18n, python.freethreaded, &optional_features)?;
    let additional_mode = select_additional_packages_mode(&theme, &i18n)?;

    let mut requirements = package_requirements(preset, &optional_features);
    let requirements_file = match additional_mode {
        AdditionalPackagesMode::RequirementsTxt => {
            let path: String = Input::with_theme(&theme)
                .with_prompt(i18n.tr("requirements_path.prompt"))
                .default("requirements.txt".to_string())
                .interact_text()?;
            Some(PathBuf::from(path))
        }
        AdditionalPackagesMode::DirectInput => {
            requirements.extend(read_direct_requirements(&theme, &i18n)?);
            None
        }
        AdditionalPackagesMode::Skip => None,
    };

    let output_format = select_output_format(&theme, &i18n)?;
    let target = if python.freethreaded {
        format!("{target}-freethreaded")
    } else {
        target
    };

    println!(
        "{}",
        i18n.format(
            "resolving_python",
            &[("line", python.label()), ("target", target.clone())]
        )
    );
    let python_version = crate::pbs::resolve_latest_python_version(python.line, &target).await?;

    let cfg = build_config(
        bundle_name,
        target,
        python_version,
        requirements,
        requirements_file,
        output_format,
    );
    cfg.validate()?;

    print_summary(&cfg, &output, &i18n);

    if !Confirm::with_theme(&theme)
        .with_prompt(i18n.tr("confirm_build.prompt"))
        .default(true)
        .interact()?
    {
        bail!("{}", i18n.tr("cancelled"));
    }

    if output.exists()
        && !Confirm::with_theme(&theme)
            .with_prompt(i18n.format(
                "overwrite.prompt",
                &[("path", output.display().to_string())],
            ))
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

fn select_language(theme: &ColorfulTheme) -> Result<Language> {
    let choices = ["English", "日本語"];
    let selected = Select::with_theme(theme)
        .with_prompt("Language / 言語")
        .items(choices)
        .default(0)
        .interact()?;
    Ok(match selected {
        1 => Language::Japanese,
        _ => Language::English,
    })
}

fn select_target_platform(theme: &ColorfulTheme, i18n: &I18n) -> Result<TargetPlatform> {
    let choices = [
        "Windows x86_64",
        "Linux x86_64",
        "Linux aarch64",
        "macOS x86_64",
        "macOS aarch64",
    ];
    let selected = Select::with_theme(theme)
        .with_prompt(i18n.tr("target_platform.prompt"))
        .items(choices)
        .default(0)
        .interact()?;
    Ok(match selected {
        0 => TargetPlatform::WindowsX86_64,
        1 => TargetPlatform::LinuxX86_64,
        2 => TargetPlatform::LinuxAarch64,
        3 => TargetPlatform::MacosX86_64,
        _ => TargetPlatform::MacosAarch64,
    })
}

fn select_python(theme: &ColorfulTheme, i18n: &I18n) -> Result<PythonSelection> {
    let normal = PYTHON_LINES.iter().map(|line| PythonSelection {
        line: *line,
        freethreaded: false,
    });
    let advanced = FREETHREADED_LINES.iter().map(|line| PythonSelection {
        line: *line,
        freethreaded: true,
    });
    let selections: Vec<PythonSelection> = normal.chain(advanced).collect();
    let choices: Vec<String> = selections
        .iter()
        .map(|selection| selection.label())
        .collect();
    let selected = Select::with_theme(theme)
        .with_prompt(i18n.tr("python_line.prompt"))
        .items(&choices)
        .default(3)
        .interact()?;
    Ok(selections[selected])
}

fn select_preset(theme: &ColorfulTheme, i18n: &I18n) -> Result<Preset> {
    let choices = [
        i18n.tr("preset.base").to_string(),
        i18n.tr("preset.automation").to_string(),
        i18n.tr("preset.datascience").to_string(),
        i18n.tr("preset.webserver").to_string(),
        i18n.tr("preset.custom").to_string(),
    ];
    let selected = Select::with_theme(theme)
        .with_prompt(i18n.tr("preset.prompt"))
        .items(&choices)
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

fn select_optional_features(
    theme: &ColorfulTheme,
    i18n: &I18n,
    freethreaded: bool,
) -> Result<Vec<OptionalFeature>> {
    let notebook_label = if freethreaded {
        i18n.tr("feature.notebook.freethreaded").to_string()
    } else {
        i18n.tr("feature.notebook").to_string()
    };
    let choices = [
        notebook_label,
        i18n.tr("feature.streamlit").to_string(),
        i18n.tr("feature.measurement").to_string(),
        i18n.tr("feature.dev").to_string(),
        i18n.tr("feature.gui").to_string(),
    ];
    let selected = MultiSelect::with_theme(theme)
        .with_prompt(i18n.tr("optional_features.prompt"))
        .items(&choices)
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

fn confirm_freethreaded_notebook(
    theme: &ColorfulTheme,
    i18n: &I18n,
    freethreaded: bool,
    optional_features: &[OptionalFeature],
) -> Result<()> {
    if !freethreaded || !optional_features.contains(&OptionalFeature::Notebook) {
        return Ok(());
    }

    if Confirm::with_theme(theme)
        .with_prompt(i18n.tr("freethreaded_notebook.confirm"))
        .default(false)
        .interact()?
    {
        Ok(())
    } else {
        bail!("{}", i18n.tr("cancelled"));
    }
}

fn select_additional_packages_mode(
    theme: &ColorfulTheme,
    i18n: &I18n,
) -> Result<AdditionalPackagesMode> {
    let choices = [
        i18n.tr("additional.skip"),
        "requirements.txt".to_string(),
        i18n.tr("additional.direct"),
    ];
    let selected = Select::with_theme(theme)
        .with_prompt(i18n.tr("additional_packages.prompt"))
        .items(choices)
        .default(0)
        .interact()?;
    Ok(match selected {
        1 => AdditionalPackagesMode::RequirementsTxt,
        2 => AdditionalPackagesMode::DirectInput,
        _ => AdditionalPackagesMode::Skip,
    })
}

fn read_direct_requirements(theme: &ColorfulTheme, i18n: &I18n) -> Result<Vec<String>> {
    let mut requirements = Vec::new();
    loop {
        let line: String = Input::with_theme(theme)
            .with_prompt(i18n.tr("direct_requirement.prompt"))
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

fn select_output_format(theme: &ColorfulTheme, i18n: &I18n) -> Result<OutputFormat> {
    let choices = [i18n.tr("output.zip"), i18n.tr("output.folder")];
    let selected = Select::with_theme(theme)
        .with_prompt(i18n.tr("output_format.prompt"))
        .items(choices)
        .default(0)
        .interact()?;
    Ok(match selected {
        1 => OutputFormat::FolderOnly,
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

fn print_summary(cfg: &BuildConfig, output: &PathBuf, i18n: &I18n) {
    println!();
    println!("{}", i18n.tr("summary.title"));
    println!("  {}: {}", i18n.tr("summary.config_file"), output.display());
    println!("  {}: {}", i18n.tr("summary.bundle_name"), cfg.bundle.name);
    println!(
        "  {}: {}",
        i18n.tr("summary.output_dir"),
        cfg.bundle.output_dir.display()
    );
    println!("  Target: {}", cfg.python.target);
    println!("  Python: {}", cfg.python.version);
    println!("  {}: preinstall", i18n.tr("summary.mode"));
    println!(
        "  {}: {}",
        i18n.tr("summary.archive"),
        archive_label(cfg.archive.format, i18n)
    );
    if cfg.dependencies.requirements.is_empty() && cfg.dependencies.requirements_file.is_none() {
        println!(
            "  {}: {}",
            i18n.tr("summary.packages"),
            i18n.tr("summary.none")
        );
    } else {
        println!(
            "  {}: {} {}",
            i18n.tr("summary.packages"),
            cfg.dependencies.requirements.len(),
            i18n.tr("summary.inline")
        );
        if let Some(path) = &cfg.dependencies.requirements_file {
            println!("  {}: {}", i18n.tr("summary.req_file"), path.display());
        }
    }
    println!();
}

fn archive_label(format: ArchiveFormat, i18n: &I18n) -> String {
    match format {
        ArchiveFormat::Zip => i18n.tr("output.zip"),
        ArchiveFormat::None => i18n.tr("output.folder"),
    }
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

fn target_triple(platform: TargetPlatform) -> String {
    let target = match platform {
        TargetPlatform::WindowsX86_64 => "x86_64-pc-windows-msvc",
        TargetPlatform::LinuxX86_64 => "x86_64-unknown-linux-gnu",
        TargetPlatform::LinuxAarch64 => "aarch64-unknown-linux-gnu",
        TargetPlatform::MacosX86_64 => "x86_64-apple-darwin",
        TargetPlatform::MacosAarch64 => "aarch64-apple-darwin",
    };
    target.to_string()
}

#[cfg(test)]
mod tests {
    use super::{
        build_config, package_requirements, target_triple, OptionalFeature, OutputFormat, Preset,
        PythonSelection, TargetPlatform,
    };
    use crate::config::{ArchiveFormat, DependencyMode};

    #[test]
    fn maps_target_triples() {
        assert_eq!(
            target_triple(TargetPlatform::WindowsX86_64),
            "x86_64-pc-windows-msvc"
        );
        assert_eq!(
            target_triple(TargetPlatform::LinuxAarch64),
            "aarch64-unknown-linux-gnu"
        );
        assert_eq!(
            target_triple(TargetPlatform::MacosAarch64),
            "aarch64-apple-darwin"
        );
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

    #[test]
    fn labels_freethreaded_as_advanced_python_selection() {
        let selection = PythonSelection {
            line: "3.14",
            freethreaded: true,
        };

        assert_eq!(selection.label(), "3.14 latest (freethreaded, Advanced)");
    }
}
