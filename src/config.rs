//! `config.toml`: nothing in it is needed, and nothing in it is a secret.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use anyhow::Context;

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Config {
    /// What the phone and Aeri call this bridge.
    pub name: Option<String>,
    /// Where Aeri listens, if it isn't on this computer or not found by itself.
    pub aeri: Option<SocketAddr>,
    /// The phone's address, for networks where devices can't announce themselves.
    pub phone: Option<IpAddr>,
    /// The network interfaces to use. None named: all but those of containers.
    pub interfaces: Vec<String>,
    /// Keep the pairings' keys in a private file even if there's a keyring.
    pub no_keyring: bool,
    /// `error`, `warn`, `info`, `debug` or `off`.
    pub log: Option<log::LevelFilter>,
}

/// `$VAR/prismbridge`, or the same under the home directory's `default`.
pub fn dir(var: &str, default: &str) -> anyhow::Result<PathBuf> {
    let base = std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = base.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(default)));
    Ok(base.with_context(|| format!("neither ${var} nor $HOME is set"))?.join("prismbridge"))
}

pub fn path() -> anyhow::Result<PathBuf> {
    Ok(dir("XDG_CONFIG_HOME", ".config")?.join("config.toml"))
}

pub fn load() -> anyhow::Result<Config> {
    let path = path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).with_context(|| format!("{} can't be read", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(e).with_context(|| format!("{} can't be opened", path.display())),
    }
}

impl Config {
    pub fn name(&self) -> String {
        let host = || std::fs::read_to_string("/proc/sys/kernel/hostname").ok().map(|h| format!("Prism on {}", h.trim()));
        crate::util::shown(&self.name.clone().or_else(host).unwrap_or_else(|| "PrismBridge".into()), 40)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read_and_a_slip_is_told() {
        let c: Config = toml::from_str("name = 'Desk'\nphone = '192.168.1.20'\nlog = 'debug'\nno-keyring = true").unwrap();
        assert_eq!(
            (c.name().as_str(), c.phone, c.log, c.no_keyring),
            ("Desk", Some("192.168.1.20".parse().unwrap()), Some(log::LevelFilter::Debug), true)
        );
        assert!(toml::from_str::<Config>("phnoe = '192.168.1.20'").is_err());
    }
}
