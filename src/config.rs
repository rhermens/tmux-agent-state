use serde::Deserialize;
use std::{env, fs, io, num::NonZeroU64, path::PathBuf, time::Duration};
use unicode_width::UnicodeWidthChar;

const DEFAULT_CONFIG: &str = include_str!("../config.toml");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub spinner_frames: Vec<String>,
    idle_icon: String,
    use_idle_icon: bool,
    poll_interval_ms: NonZeroU64,
}

impl Config {
    pub fn idle_icon(&self) -> Option<&str> {
        self.use_idle_icon.then_some(self.idle_icon.as_str())
    }

    pub fn poll_interval(&self) -> Duration {
        Duration::from_millis(self.poll_interval_ms.get())
    }
}

pub fn load() -> Result<Config, String> {
    let path = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".config")))
        .map(|dir| dir.join("tmux-agent-state/config.toml"));

    if let Some(path) = path {
        match fs::read_to_string(&path) {
            Ok(text) => {
                return parse(&text).map_err(|error| format!("{}: {error}", path.display()));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }

    parse("").map_err(|error| format!("bundled config.toml: {error}"))
}

fn parse(text: &str) -> Result<Config, String> {
    let mut settings: toml::Table =
        toml::from_str(DEFAULT_CONFIG).map_err(|error| error.to_string())?;
    settings.extend(toml::from_str::<toml::Table>(text).map_err(|error| error.to_string())?);
    let config: Config = settings
        .try_into()
        .map_err(|error: toml::de::Error| error.to_string())?;
    if !valid_icon(&config.idle_icon) {
        return Err("idle_icon must be one visible, single-column character other than ;".into());
    }
    if config.spinner_frames.is_empty() {
        return Err("spinner_frames needs at least one frame".into());
    }
    for (index, frame) in config.spinner_frames.iter().enumerate() {
        if !valid_icon(frame) {
            return Err(format!(
                "spinner_frames[{index}] must be one visible, single-column character other than ;"
            ));
        }
        if frame == &config.idle_icon {
            return Err(format!(
                "spinner_frames[{index}] must differ from idle_icon"
            ));
        }
    }
    Ok(config)
}

fn valid_icon(icon: &str) -> bool {
    let mut chars = icon.chars();
    chars
        .next()
        .is_some_and(|c| !c.is_whitespace() && c != ';' && c.width() == Some(1))
        && chars.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_config_retains_previous_defaults() {
        let config = parse(r#"spinner_frames = ["a"]"#).unwrap();
        assert_eq!(config.spinner_frames, ["a"]);
        assert_eq!(config.idle_icon(), None);
        assert_eq!(config.poll_interval(), Duration::from_secs(1));
    }

    #[test]
    fn enables_default_or_custom_idle_icon() {
        let config = parse("use_idle_icon = true").unwrap();
        assert_eq!(config.idle_icon(), Some("○"));

        let config = parse("use_idle_icon = true\nidle_icon = '●'").unwrap();
        assert_eq!(config.idle_icon(), Some("●"));
    }

    #[test]
    fn rejects_invalid_intervals_and_idle_icons() {
        for input in [
            "poll_interval_ms = 0",
            "poll_interval_ms = -1",
            "poll_interval_ms = 1.5",
            r#"idle_icon = """#,
            r#"idle_icon = "界""#,
            "idle_icon = 'x'\nspinner_frames = ['x']",
        ] {
            assert!(parse(input).is_err(), "{input}");
        }
    }

    #[test]
    fn rejects_empty_or_unusable_frames() {
        for input in [
            "spinner_frames = []",
            r#"spinner_frames = [""]"#,
            r#"spinner_frames = ["ab"]"#,
            r#"spinner_frames = ["界"]"#,
            r#"spinner_frames = ["\t"]"#,
            r#"spinner_frames = [" "]"#,
            r#"spinner_frames = ["○"]"#,
            r#"spinner_frames = [";"]"#,
        ] {
            assert!(parse(input).is_err(), "{input}");
        }
    }
}
