//! Choose the startup viewport and welcome presentation before the terminal's application modes
//! are entered.

use std::io;
use std::path::Path;

use codex_config::types::AltScreenMode;
use codex_core::config::{
    Config, ConfigLoadOptions, find_codex_home, load_config_toml_with_layer_stack,
};
use codex_tui_core::app::facts::TuiSettings;
use codex_tui_rtwk::Cli;
use codex_tui_rtwk::app::run::ScreenPolicy;
use codex_utils_absolute_path::AbsolutePathBuf;
use codex_utils_cli::CliConfigOverrides;

/// Presentation settings read from bootstrap config before the terminal opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bootstrap {
    pub screen_policy: ScreenPolicy,
    pub animations: bool,
    pub welcome: bool,
}

impl Default for Bootstrap {
    fn default() -> Self {
        Self {
            screen_policy: ScreenPolicy::Auto,
            animations: true,
            welcome: true,
        }
    }
}

pub(super) async fn bootstrap(cli: &Cli) -> Bootstrap {
    // Read the same config layers as the backend. It still owns presentation of broken config.
    let (configured, animations, welcome) = match find_codex_home() {
        Ok(home) => match load(home.as_path(), cli).await {
            Ok(loaded) => loaded,
            Err(error) => {
                tracing::debug!(%error, "could not read startup presentation config");
                (AltScreenMode::Auto, true, true)
            }
        },
        Err(_) => (AltScreenMode::Auto, true, true),
    };
    let screen_policy = if cli.no_alt_screen {
        ScreenPolicy::Inline
    } else {
        match configured {
            AltScreenMode::Always => ScreenPolicy::Alternate,
            AltScreenMode::Never => ScreenPolicy::Inline,
            AltScreenMode::Auto => ScreenPolicy::Auto,
        }
    };
    Bootstrap {
        screen_policy,
        animations,
        welcome,
    }
}

async fn load(home: &Path, cli: &Cli) -> io::Result<(AltScreenMode, bool, bool)> {
    let cwd = match cli.cwd.as_deref() {
        Some(path) => AbsolutePathBuf::relative_to_current_dir(path)?,
        None => AbsolutePathBuf::current_dir()?,
    };
    let overrides = CliConfigOverrides {
        raw_overrides: cli.config_overrides.clone(),
    }
    .parse_overrides()
    .map_err(io::Error::other)?;
    let loaded = load_config_toml_with_layer_stack(
        home,
        Some(&cwd),
        overrides,
        ConfigLoadOptions::default(),
    )
    .await?;
    Ok(loaded.config_toml.tui.map_or(
        (AltScreenMode::Auto, true, true),
        |tui| (tui.alternate_screen, tui.animations, tui.effects.welcome),
    ))
}

/// A reloaded setting cannot switch the terminal's buffer. Copy mode only owns its transcript
/// when the launch actually drew on the alternate screen.
pub(super) fn owns_transcript(config: &Config, alternate_screen: bool) -> bool {
    config.tui_fullscreen_transcript && alternate_screen
}

pub(super) fn tui_settings(config: &Config, alternate_screen: bool) -> TuiSettings {
    TuiSettings {
        transcript_owned: owns_transcript(config, alternate_screen),
        ..crate::effects::tui_settings(config)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    #[tokio::test]
    async fn terminal_mode_loads_tui_config_and_cli_override() -> anyhow::Result<()> {
        let home = tempfile::tempdir()?;
        let cwd = tempfile::tempdir()?;
        let mut cli = Cli {
            cwd: Some(cwd.path().to_owned()),
            ..Cli::default()
        };
        assert_eq!(load(home.path(), &cli).await?, (AltScreenMode::Auto, true, true));
        std::fs::File::create(home.path().join("config.toml"))?
            .write_all(b"[tui]\nalternate_screen = 'never'\nanimations = false\n[tui.effects]\nwelcome = false\n")?;
        assert_eq!(
            load(home.path(), &cli).await?,
            (AltScreenMode::Never, false, false)
        );
        cli.config_overrides
            .push("tui.alternate_screen=always".into());
        assert_eq!(
            load(home.path(), &cli).await?,
            (AltScreenMode::Always, false, false)
        );
        cli.no_alt_screen = true;
        assert_eq!(bootstrap(&cli).await.screen_policy, ScreenPolicy::Inline);
        Ok(())
    }

    #[tokio::test]
    async fn terminal_mode_physical_buffer_controls_runtime_transcript_ownership()
    -> anyhow::Result<()> {
        let home = tempfile::tempdir()?;
        let config = codex_core::config::ConfigBuilder::default()
            .codex_home(home.path().to_owned())
            .fallback_cwd(Some(home.path().to_owned()))
            .cli_overrides(vec![
                ("tui.fullscreen_transcript".into(), true.into()),
                ("tui.alternate_screen".into(), "never".into()),
            ])
            .build()
            .await?;
        // Changing the configured mode during this launch cannot switch the physical buffer.
        assert!(tui_settings(&config, true).transcript_owned);
        assert!(!tui_settings(&config, false).transcript_owned);
        Ok(())
    }
}
