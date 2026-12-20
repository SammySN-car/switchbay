//! Account profile changes and config-directory validation (11 §4).

use std::path::{Component, Path, PathBuf};

use sb_protocol::{
    AgentId, JsonRpcError, Profile, ProfileCreateParams, ProfileDeleteParams, ProfileUpdateParams,
    RpcErrorKind,
};
use sb_store::{Store, WriteOp, queries};
use serde_json::json;

use crate::selfcheck::{SelfCheckCache, SelfCheckScope};
use crate::session::{ids::new_ulid, manager::now_ms};

fn error(kind: RpcErrorKind, message: &str) -> JsonRpcError {
    JsonRpcError::new(kind, message)
}

fn invalid(message: &str) -> JsonRpcError {
    error(RpcErrorKind::ProfilePathInvalid, message)
}

fn storage_error(_: sb_store::StoreError) -> JsonRpcError {
    error(RpcErrorKind::InternalError, "Could not save profile")
}

pub(crate) fn list(store: &Store) -> Result<Vec<Profile>, JsonRpcError> {
    let conn = store.read_conn().map_err(storage_error)?;
    queries::list_profiles(&conn).map_err(storage_error)
}

fn name(value: &str) -> Result<String, JsonRpcError> {
    let trimmed = value.trim();
    let stem = trimmed
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if trimmed.is_empty()
        || trimmed.chars().count() > 64
        || trimmed.ends_with('.')
        || trimmed
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        || matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
    {
        return Err(invalid(
            "Enter a profile name that can be used as a Windows directory name",
        ));
    }
    Ok(trimmed.into())
}

fn color(value: &str) -> Result<String, JsonRpcError> {
    if value.len() != 7
        || !value.starts_with('#')
        || !value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
    {
        return Err(invalid("Profile color must use #RRGGBB"));
    }
    Ok(value.into())
}

fn keep_names(mut names: Vec<String>) -> Result<Vec<String>, JsonRpcError> {
    if names.iter().any(|name| {
        name.len() > 255
            || !name
                .bytes()
                .next()
                .is_some_and(|b| b == b'_' || b.is_ascii_alphabetic())
            || !name.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
    }) {
        return Err(invalid(
            "Enter credential environment variable names only, without values",
        ));
    }
    for name in &mut names {
        name.make_ascii_uppercase();
    }
    names.sort_unstable();
    names.dedup();
    Ok(names)
}

fn local_path(value: &str) -> Result<PathBuf, JsonRpcError> {
    let path = Path::new(value);
    if !matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
        || !path.is_absolute()
        || path.components().any(|part| part == Component::ParentDir)
        || value.chars().any(char::is_control)
    {
        return Err(invalid("Config directories must be absolute local paths"));
    }
    Ok(path.into())
}

/// The Antigravity ADC credentials file of a profile (11 §4.5). Only the path is checked: the
/// file must exist and look like a JSON file. Its contents are never opened.
fn adc_file(value: &str) -> Result<Option<String>, JsonRpcError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let path = local_path(value)
        .map_err(|_| invalid("The credentials file must be an absolute local path"))?;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Err(invalid("The credentials file must be a .json file"));
    }
    if !path.is_file() {
        return Err(invalid("The credentials file does not exist"));
    }
    Ok(Some(path.to_string_lossy().into_owned()))
}

fn resolve_directory(
    value: Option<&str>,
    default: Option<PathBuf>,
    dirs: &mut NewDirs,
    create: bool,
) -> Result<Option<String>, JsonRpcError> {
    let path = if let Some(value) = value {
        Some(local_path(value)?)
    } else {
        default
    };
    let Some(path) = path else {
        return Ok(None);
    };
    if create {
        dirs.ensure(&path)?;
    }
    if !path.is_dir() {
        return Err(invalid("Profile config directory does not exist"));
    }
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[derive(Default)]
struct NewDirs(Vec<PathBuf>);

impl NewDirs {
    fn ensure(&mut self, path: &Path) -> Result<(), JsonRpcError> {
        if path.is_dir() {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            self.ensure(parent)?;
        }
        match std::fs::create_dir(path) {
            Ok(()) => {
                self.0.push(path.into());
                Ok(())
            }
            Err(_) if path.is_dir() => Ok(()),
            Err(_) => Err(invalid("Could not create the profile config directory")),
        }
    }
}

impl Drop for NewDirs {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            let _ = std::fs::remove_dir(path);
        }
    }
}

pub(crate) fn create(
    store: &Store,
    data: &Path,
    params: ProfileCreateParams,
) -> Result<Profile, JsonRpcError> {
    let name = name(&params.name)?;
    ensure_unique(store, &name, None)?;
    let color = color(params.color.as_deref().unwrap_or("#888888"))?;
    let keep_env = keep_names(params.keep_env.unwrap_or_default())?;
    let defaults = data.join("profiles").join(&name);
    if params.create_dirs
        && defaults.exists()
        && (params.claude_config_dir.is_none()
            || params.codex_home.is_none()
            || params.gemini_cli_home.is_none())
    {
        return Err(invalid(
            "This name already has a config folder. Pick another name or enter the directories explicitly.",
        ));
    }
    let mut dirs = NewDirs::default();
    let hint = |agent| params.create_dirs.then(|| defaults.join(agent));
    let profile = Profile {
        profile_id: format!("prf_{}", new_ulid()),
        name,
        color,
        claude_config_dir: resolve_directory(
            params.claude_config_dir.as_deref(),
            hint("claude"),
            &mut dirs,
            params.create_dirs,
        )?,
        codex_home: resolve_directory(
            params.codex_home.as_deref(),
            hint("codex"),
            &mut dirs,
            params.create_dirs,
        )?,
        gemini_cli_home: resolve_directory(
            params.gemini_cli_home.as_deref(),
            hint("gemini"),
            &mut dirs,
            params.create_dirs,
        )?,
        agy_adc_file: params
            .agy_adc_file
            .as_deref()
            .map(adc_file)
            .transpose()?
            .flatten(),
        is_default: false,
        created_at: now_ms(),
        keep_env: Some(keep_env),
        claude_login_storage: None,
        gemini_login_storage: None,
    };
    save_new(store, &profile)?;
    dirs.0.clear();
    Ok(with_storage(profile))
}

pub(crate) fn update(
    store: &Store,
    params: ProfileUpdateParams,
    live: bool,
) -> Result<Profile, JsonRpcError> {
    let mut profile = find(store, &params.profile_id)?;
    if profile.is_default {
        return Err(invalid("The default account profile cannot be changed"));
    }
    if let Some(value) = params.name {
        profile.name = name(&value)?;
        ensure_unique(store, &profile.name, Some(&profile.profile_id))?;
    }
    if let Some(value) = params.color {
        profile.color = color(&value)?;
    }
    let mut dirs = NewDirs::default();
    let paths = [
        (params.claude_config_dir, &mut profile.claude_config_dir),
        (params.codex_home, &mut profile.codex_home),
        (params.gemini_cli_home, &mut profile.gemini_cli_home),
    ];
    for (new, old) in paths {
        if let Some(new) = new {
            if old.as_deref() == Some(new.as_str()) {
                continue;
            }
            if live {
                return Err(profile_in_use());
            }
            *old = resolve_directory(Some(&new), None, &mut dirs, false)?;
        }
    }
    if let Some(new) = params.agy_adc_file {
        let new = adc_file(&new)?;
        if new != profile.agy_adc_file {
            if live {
                return Err(profile_in_use());
            }
            profile.agy_adc_file = new;
        }
    }
    if let Some(names) = params.keep_env {
        profile.keep_env = Some(keep_names(names)?);
    }
    write(
        store,
        WriteOp::UpdateProfile {
            profile: profile.clone(),
            updated_at: now_ms(),
        },
    )?;
    Ok(with_storage(profile))
}

pub(crate) fn delete(store: &Store, params: ProfileDeleteParams) -> Result<(), JsonRpcError> {
    let profile = find(store, &params.profile_id)?;
    if profile.is_default {
        return Err(profile_in_use());
    }
    if params.delete_dirs {
        return Err(error(
            RpcErrorKind::InvalidParams,
            "Profiles can be deleted without deleting their config directories",
        ));
    }
    if store
        .read_conn()
        .and_then(|conn| queries::profile_referenced(&conn, &params.profile_id))
        .map_err(storage_error)?
    {
        return Err(profile_in_use());
    }
    write(
        store,
        WriteOp::DeleteProfile {
            profile_id: params.profile_id,
        },
    )
}

fn save_new(store: &Store, profile: &Profile) -> Result<(), JsonRpcError> {
    write(
        store,
        WriteOp::UpsertProfile {
            profile_id: profile.profile_id.clone(),
            name: profile.name.clone(),
            color: profile.color.clone(),
            claude_config_dir: profile.claude_config_dir.clone(),
            codex_home: profile.codex_home.clone(),
            gemini_cli_home: profile.gemini_cli_home.clone(),
            agy_adc_file: profile.agy_adc_file.clone(),
            gemini_share_trust: true,
            env_json: "{}".into(),
            keep_env_json: json!(profile.keep_env.as_deref().unwrap_or_default()).to_string(),
            created_at: profile.created_at,
            updated_at: now_ms(),
        },
    )
}

fn write(store: &Store, op: WriteOp) -> Result<(), JsonRpcError> {
    let writer = store.writer();
    writer.try_send(op).map_err(storage_error)?;
    let handle = tokio::runtime::Handle::current();
    tokio::task::block_in_place(|| handle.block_on(writer.flush())).map_err(storage_error)
}

fn ensure_unique(store: &Store, name: &str, except: Option<&str>) -> Result<(), JsonRpcError> {
    let folded = name.to_lowercase();
    if list(store)?
        .iter()
        .any(|p| p.name.to_lowercase() == folded && Some(p.profile_id.as_str()) != except)
    {
        return Err(invalid("A profile already uses that name"));
    }
    Ok(())
}

fn find(store: &Store, id: &str) -> Result<Profile, JsonRpcError> {
    list(store)?
        .into_iter()
        .find(|profile| profile.profile_id == id)
        .ok_or_else(profile_not_found)
}

fn profile_not_found() -> JsonRpcError {
    error(RpcErrorKind::ProfileNotFound, "Profile not found")
}
fn profile_in_use() -> JsonRpcError {
    error(RpcErrorKind::ProfileInUse, "Profile is in use")
}

pub(crate) fn with_storage(mut profile: Profile) -> Profile {
    if profile.is_default {
        return profile;
    }
    if let Some(path) = &profile.claude_config_dir
        && Path::new(path).join(".credentials.json").is_file()
    {
        profile.claude_login_storage = Some("in this profile (file)".into());
    }
    if let Some(path) = &profile.gemini_cli_home {
        let config = Path::new(path).join(".gemini");
        if ["oauth_creds.json", "gemini-credentials.json"]
            .iter()
            .any(|name| config.join(name).is_file())
        {
            profile.gemini_login_storage = Some("in this profile".into());
        }
    }
    profile
}

pub(crate) fn storage_check(store: &Store, id: &str, agent: AgentId) -> Option<bool> {
    let profile = find(store, id).ok()?;
    let profile = with_storage(profile);
    match agent {
        AgentId::Claude => profile
            .claude_config_dir
            .map(|_| profile.claude_login_storage.is_some()),
        AgentId::Gemini => profile
            .gemini_cli_home
            .map(|_| profile.gemini_login_storage.is_some()),
        _ => None,
    }
}

pub(crate) fn with_checks(profile: Profile, cache: &SelfCheckCache) -> Profile {
    let mut profile = with_storage(profile);
    if profile.is_default {
        return profile;
    }
    let key = format!("loginStorage:{}", profile.profile_id);
    let checked = |scope| {
        cache
            .scope_file(scope)
            .values()
            .any(|entry| entry.flags.get(&key).is_some_and(Option::is_some))
    };
    if profile.claude_login_storage.is_none() && checked(SelfCheckScope::Claude) {
        profile.claude_login_storage =
            Some("OS credential store (may be shared between profiles)".into());
    }
    if profile.gemini_login_storage.is_none() && checked(SelfCheckScope::Gemini) {
        profile.gemini_login_storage = Some("env-based (environment or ADC auth)".into());
    }
    profile
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn profile_keeps_variable_names_and_deletes_only_metadata() {
        let temp = tempfile::TempDir::new().expect("test data");
        let store = Store::open(&temp.path().join("profiles.sqlite")).expect("profile store");
        let params = |keep_env| ProfileCreateParams {
            name: "Studio".into(),
            color: Some("#447799".into()),
            claude_config_dir: None,
            codex_home: None,
            gemini_cli_home: None,
            agy_adc_file: None,
            keep_env: Some(keep_env),
            create_dirs: true,
        };
        assert!(create(&store, temp.path(), params(vec!["API_KEY=value".into()])).is_err());
        let profile = create(
            &store,
            temp.path(),
            params(vec!["Anthropic_api_key".into()]),
        )
        .expect("create profile");
        assert_eq!(
            profile.keep_env.as_deref(),
            Some(["ANTHROPIC_API_KEY".into()].as_slice())
        );
        let config = temp.path().join("profiles").join("Studio").join("claude");
        assert_eq!(profile.claude_config_dir.as_deref(), config.to_str());
        assert!(config.is_dir());
        delete(
            &store,
            ProfileDeleteParams {
                profile_id: profile.profile_id.clone(),
                delete_dirs: false,
                confirm_paths: None,
            },
        )
        .expect("delete profile metadata");
        assert!(find(&store, &profile.profile_id).is_err());
        assert!(config.is_dir());
    }
}
