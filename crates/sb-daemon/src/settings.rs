//! Configuration IPC. One lock serializes merge validation and atomic replacement.

use std::path::PathBuf;
use std::sync::Mutex;

use sb_config::{ConfigError, SwitchbayConfig, apply_merge_patch, save_atomic};
use sb_protocol::{ConfigSetParams, JsonRpcError, RpcErrorKind};
use serde_json::{Value, json};

pub(crate) struct Settings {
    path: PathBuf,
    config: Mutex<SwitchbayConfig>,
}

impl Settings {
    pub(crate) fn new(path: PathBuf, config: SwitchbayConfig) -> Self {
        Self {
            path,
            config: Mutex::new(config),
        }
    }

    pub(crate) fn get(&self) -> Value {
        let config = self
            .config
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        json!({"config": *config, "path": self.path})
    }

    pub(crate) fn set(&self, params: Value) -> Result<Value, JsonRpcError> {
        let p: ConfigSetParams = serde_json::from_value(params).map_err(|_| {
            error(ConfigError::Invalid {
                key: "patch".into(),
                reason: "expected an object".into(),
            })
        })?;
        if !p.patch.is_object() {
            return Err(error(ConfigError::Invalid {
                key: "patch".into(),
                reason: "expected an object".into(),
            }));
        }
        let mut config = self
            .config
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let updated = apply_merge_patch(&config, &p.patch).map_err(error)?;
        save_atomic(&updated, &self.path).map_err(error)?;
        *config = updated;
        Ok(json!({"config": *config}))
    }
}

fn error(fault: ConfigError) -> JsonRpcError {
    let kind = RpcErrorKind::ConfigInvalid;
    let message = fault.to_string();
    let (key, reason) = match fault {
        ConfigError::Invalid { key, reason } => (key, reason),
        ConfigError::Io(reason) => ("config.toml".to_owned(), reason),
    };
    JsonRpcError {
        code: kind.code(),
        message,
        data: Some(json!({"kind":kind, "key":key, "reason":reason})),
    }
}

#[cfg(test)]
mod tests {
    use super::{Settings, SwitchbayConfig, json};

    #[test]
    fn invalid_merge_preserves_the_last_saved_configuration() {
        let dir = tempfile::tempdir().expect("isolated settings");
        let path = dir.path().join("config.toml");
        let settings = Settings::new(path.clone(), SwitchbayConfig::default());
        settings
            .set(json!({"patch":{"terminal":{"font_size":18}}}))
            .expect("valid save");
        let original = std::fs::read(&path).expect("saved config");
        let error = settings
            .set(json!({"patch":{"terminal":{"font_size":1000}}}))
            .expect_err("invalid size");
        assert_eq!(error.code, -32060);
        assert!(error.message.contains("terminal.font_size"));
        assert_eq!(settings.get()["config"]["terminal"]["font_size"], 18);
        assert_eq!(std::fs::read(path).expect("preserved config"), original);
    }
}
