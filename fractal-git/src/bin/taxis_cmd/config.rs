//! Module: taxis_cmd::config — Repository Configuration CLI Dispatcher
//! File Path: src/bin/taxis_cmd/config.rs
//! Architecture Role: CLI dispatcher for 'taxis config', wrapping the structured fg-index
//!   configuration model (sections, subsections, quoting, atomic single-entry rewrites).
//! Dependencies & Triggers: Dispatched by 'taxis config'.
//! Responsibilities: Provide --list, --get, --get-all, --add, --unset and plain key/value
//!   updates across any section, including dotted subsection specs such as submodule."q".url.
//! Exit Semantics & Design Rationale:
//!   - A missing value exits 1 and garbage input exits 1, matching git config --get.
//!   - An --unset that matched nothing exits 5, which is the status git config --unset uses
//!     to mean "the key was not there", so wrappers can branch on it.
//!   - A rejected conflict.mode value never reaches the file; validation happens before the
//!     rewrite, and a failed rewrite reports [CONFIG_WRITE_INVALID] instead of leaving a
//!     half-written config behind.

use std::path::{Path, PathBuf};
use std::process::exit;

use fg_core::models::ConflictPresentationMode;
pub use fg_index::config::RepoConfig;
use fg_index::config::{
    read_config, read_value, set_value, unset_value, ConfigEntry, ConfigError, ConfigKey,
    ConfigWriteMode,
};
use fg_native::RepoDocument;
use fractal_git::constants::cli::CliTag;

use super::common::{fail_io, fail_usage, print_json, reject, CliContext, EXIT_REJECTED};

/// Resolves the sibling `repo.txc` container when `config_path` addresses `<repo_dir>/config`.
fn native_container_for_config(config_path: &Path) -> Option<PathBuf> {
    if config_path.file_name().and_then(|n| n.to_str()) != Some("config") {
        return None;
    }
    let repo_dir = config_path.parent()?;
    let common_dir = super::repo_view_locate::resolve_common_dir(repo_dir);
    let container = fg_native::container_path(&common_dir);
    container.is_file().then_some(container)
}

fn map_native_config_err(err: fg_native::NativeError) -> ConfigError {
    match err {
        fg_native::NativeError::Io(io_err) => ConfigError::Io(io_err),
        other => ConfigError::InvalidKey(other.to_string()),
    }
}

fn is_internal_conf_section(section: &str) -> bool {
    section == "symref" || section == super::container_transaction::OPHEAD_CONF_SECTION
}

fn is_secret_conf_key(section: &str, subsection: Option<&str>, name: &str) -> bool {
    section.eq_ignore_ascii_case("core")
        && subsection.is_none()
        && name.eq_ignore_ascii_case("authoritysecret")
}

/// Loads effective repository configuration, overlaying TAXC `CONF` entries over user/system layers.
pub(crate) fn load_repo_config(git_dir: &Path) -> RepoConfig {
    let common_dir = super::repo_view_locate::resolve_common_dir(git_dir);
    let container = fg_native::container_path(&common_dir);
    if container.is_file() {
        let mut cfg = RepoConfig::load_global_only(git_dir);
        if let Ok(conf) = RepoDocument::load_conf_section(&container) {
            for entry in conf.entries() {
                if is_internal_conf_section(&entry.section)
                    || is_secret_conf_key(&entry.section, entry.subsection.as_deref(), &entry.name)
                {
                    continue;
                }
                if let Ok(key) =
                    ConfigKey::new(&entry.section, entry.subsection.as_deref(), &entry.name)
                {
                    cfg.apply_entry(&key, Some(&entry.value));
                }
            }
        }
        return cfg;
    }
    RepoConfig::load(git_dir)
}

/// Reads all user-visible configuration entries from `repo.txc` `CONF` or an external config file.
pub(crate) fn read_repo_config(config_path: &Path) -> Result<Vec<ConfigEntry>, ConfigError> {
    if let Some(container) = native_container_for_config(config_path) {
        let conf = RepoDocument::load_conf_section(&container).map_err(map_native_config_err)?;
        let mut out = Vec::with_capacity(conf.entries().len());
        for entry in conf.entries() {
            if is_internal_conf_section(&entry.section)
                || is_secret_conf_key(&entry.section, entry.subsection.as_deref(), &entry.name)
            {
                continue;
            }
            if let Ok(key) =
                ConfigKey::new(&entry.section, entry.subsection.as_deref(), &entry.name)
            {
                out.push(ConfigEntry::new(key, Some(entry.value.clone())));
            }
        }
        return Ok(out);
    }
    Ok(read_config(config_path)?
        .into_iter()
        .filter(|entry| {
            let key = entry.key();
            !is_secret_conf_key(key.section(), key.subsection(), key.name())
        })
        .collect())
}

/// Reads the last value for `key` from `repo.txc` `CONF` or an external config file.
pub(crate) fn read_repo_value(
    config_path: &Path,
    key: &ConfigKey,
) -> Result<Option<String>, ConfigError> {
    if is_secret_conf_key(key.section(), key.subsection(), key.name()) {
        return Ok(None);
    }
    if let Some(container) = native_container_for_config(config_path) {
        if is_internal_conf_section(key.section()) {
            return Ok(None);
        }
        let conf = RepoDocument::load_conf_section(&container).map_err(map_native_config_err)?;
        return Ok(conf
            .get(key.section(), key.subsection(), key.name())
            .map(str::to_owned));
    }
    read_value(config_path, key)
}

/// Updates one key in `repo.txc` `CONF` (zero loose `.taxis/config` file) or an external config file.
pub(crate) fn set_repo_value(
    config_path: &Path,
    key: &ConfigKey,
    value: &str,
    mode: ConfigWriteMode,
) -> Result<(), ConfigError> {
    if let Some(container) = native_container_for_config(config_path) {
        return RepoDocument::update_conf_atomic(&container, |conf| match mode {
            ConfigWriteMode::Replace => {
                conf.set(key.section(), key.subsection(), key.name(), value)
            }
            ConfigWriteMode::Add => conf.add(key.section(), key.subsection(), key.name(), value),
        })
        .map_err(map_native_config_err);
    }
    if let Some(parent) = config_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    set_value(config_path, key, value, mode)
}

/// Unsets matching entries in `repo.txc` `CONF` or an external config file.
pub(crate) fn unset_repo_value(
    config_path: &Path,
    key: &ConfigKey,
    literal: Option<&str>,
) -> Result<usize, ConfigError> {
    if let Some(container) = native_container_for_config(config_path) {
        return RepoDocument::update_conf_atomic(&container, |conf| {
            Ok(conf.unset(key.section(), key.subsection(), key.name(), literal))
        })
        .map_err(map_native_config_err);
    }
    if let Some(parent) = config_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    unset_value(config_path, key, literal)
}

/// Container-aware section-spec config writer.
pub(crate) fn write_config_entry(
    config_path: &Path,
    section_spec: &str,
    name: &str,
    value: &str,
) -> std::io::Result<()> {
    let key = ConfigKey::from_section_spec(section_spec, name)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidInput, err.to_string()))?;
    set_repo_value(config_path, &key, value, ConfigWriteMode::Replace)
        .map_err(|err| std::io::Error::other(err.to_string()))
}

/// The operation a 'taxis config' invocation asks for.
#[derive(Debug)]
enum ConfigAction {
    /// Print every entry in file order.
    List,
    /// Print the last value stored for one key.
    Get(String),
    /// Print every value stored for one key.
    GetAll(String),
    /// Write one value, replacing or appending, in the requested mode.
    Set {
        spec: String,
        value: String,
        mode: ConfigWriteMode,
    },
    /// Remove every entry matching the key, optionally restricted to one literal value.
    Unset {
        spec: String,
        literal: Option<String>,
    },
}

/// Git's status for --unset matching no entry.
const EXIT_NO_MATCH: i32 = 5;

/// Resolves the effective target configuration file path.
fn resolve_config_target(
    ctx: &CliContext,
    is_global: bool,
    explicit_file: Option<PathBuf>,
) -> PathBuf {
    if let Some(file) = explicit_file {
        return file;
    }
    if is_global {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        return home
            .map(|h| h.join(".gitconfig"))
            .unwrap_or_else(|| PathBuf::from(".gitconfig"));
    }
    ctx.git_dir.join("config")
}

/// Dispatches the 'taxis config' command.
pub fn handle_config(ctx: &CliContext) {
    let (action, config_path) = parse_action(ctx);
    match action {
        ConfigAction::List => run_list(ctx, &config_path),
        ConfigAction::Get(spec) => run_get(&config_path, &spec),
        ConfigAction::GetAll(spec) => run_get_all(&config_path, &spec),
        ConfigAction::Set { spec, value, mode } => {
            run_set(ctx, (&config_path, &spec), (&value, mode))
        }
        ConfigAction::Unset { spec, literal } => {
            run_unset(ctx, (&config_path, &spec), literal.as_deref())
        }
    }
}

/// Prints usage and options help for `taxis config`.
pub fn print_config_help() {
    println!(
        "Usage: taxis config [options] [<key> [<value>]]\n\n\
         Get and set repository or global options.\n\n\
         Options:\n\
           --global            Use global config file (~/.gitconfig)\n\
           --local             Use repository config file (.git/config, default)\n\
           -f, --file <file>   Use given config file\n\
           -l, --list          List all variables set in config file\n\
           --get <key>         Get value for given key\n\
           --get-all <key>     Get all values for a multi-valued key\n\
           --add <key> <val>   Add a new line without altering existing values\n\
           --unset <key>       Remove a variable\n\
           -h, --help          Show this help message"
    );
}

#[derive(Default)]
struct ConfigFlags<'a> {
    list: bool,
    wants_get: bool,
    wants_get_all: bool,
    wants_add: bool,
    wants_unset: bool,
    is_global: bool,
    explicit_file: Option<PathBuf>,
    positional: Vec<&'a str>,
}

/// Parses the argument vector into one [ConfigAction] and target path.
fn parse_action(ctx: &CliContext) -> (ConfigAction, PathBuf) {
    let flags = parse_config_flags(&ctx.args);
    let config_path = resolve_config_target(ctx, flags.is_global, flags.explicit_file.clone());
    let action = build_config_action(&flags);
    (action, config_path)
}

fn parse_config_flags(args: &[String]) -> ConfigFlags<'_> {
    let mut flags = ConfigFlags::default();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "-h" | "--help" => {
                print_config_help();
                exit(0);
            }
            "--list" | "-l" => flags.list = true,
            "--get" => flags.wants_get = true,
            "--get-all" => flags.wants_get_all = true,
            "--add" => flags.wants_add = true,
            "--unset" => flags.wants_unset = true,
            "--replace-all" | "--local" => {}
            "--global" => flags.is_global = true,
            "-f" | "--file" if index + 1 < args.len() => {
                flags.explicit_file = Some(PathBuf::from(&args[index + 1]));
                index += 1;
            }
            other if other.starts_with("--file=") => {
                flags.explicit_file = Some(PathBuf::from(&other["--file=".len()..]));
            }
            other if other.starts_with('-') => {
                reject(CliTag::ERROR, format!("unknown config flag '{other}'"));
            }
            other => flags.positional.push(other),
        }
        index += 1;
    }
    flags
}

fn build_config_action(flags: &ConfigFlags<'_>) -> ConfigAction {
    if flags.list {
        return ConfigAction::List;
    }
    if flags.wants_get {
        let Some(spec) = flags.positional.first() else {
            fail_usage("taxis config --get <key>");
        };
        return ConfigAction::Get((*spec).to_string());
    }
    if flags.wants_get_all {
        let Some(spec) = flags.positional.first() else {
            fail_usage("taxis config --get-all <key>");
        };
        return ConfigAction::GetAll((*spec).to_string());
    }
    if flags.wants_unset {
        let Some(spec) = flags.positional.first() else {
            fail_usage("taxis config --unset <key> [<value>]");
        };
        return ConfigAction::Unset {
            spec: (*spec).to_string(),
            literal: flags.positional.get(1).map(|v| (*v).to_string()),
        };
    }
    if flags.wants_add {
        let (Some(spec), Some(value)) = (flags.positional.first(), flags.positional.get(1)) else {
            fail_usage("taxis config --add <key> <value>");
        };
        return ConfigAction::Set {
            spec: (*spec).to_string(),
            value: (*value).to_string(),
            mode: ConfigWriteMode::Add,
        };
    }
    match (flags.positional.first(), flags.positional.get(1)) {
        (Some(spec), Some(value)) => ConfigAction::Set {
            spec: (*spec).to_string(),
            value: (*value).to_string(),
            mode: ConfigWriteMode::Replace,
        },
        (Some(spec), None) => ConfigAction::Get((*spec).to_string()),
        _ => fail_usage(
            "taxis config [--global] [--local] [-f <file>] [--list] [--get <key>] [--add] [--unset] [<key> [<value>]]",
        ),
    }
}

/// Parses a key specification or terminates with the same status git uses for a bad key.
fn resolve_key(spec: &str) -> ConfigKey {
    match ConfigKey::parse(spec) {
        Ok(key) => key,
        Err(error) => reject(CliTag::ERROR, format!("invalid config key: {error}")),
    }
}

/// Refuses a conflict.mode value the presentation engine cannot honour.
fn validate_conflict_mode(key: &ConfigKey, value: &str) {
    let is_conflict_mode =
        key.section() == "conflict" && key.subsection().is_none() && key.name() == "mode";
    if is_conflict_mode && ConflictPresentationMode::parse_str(value).is_none() {
        reject(
            CliTag::ERROR,
            format!(
                "invalid conflict mode '{value}'; expected agent-algebraic, git-compat, or diff3"
            ),
        );
    }
}

/// Prints every entry in file order, bare keys without a separator exactly like git --list.
fn run_list(ctx: &CliContext, config_path: &std::path::Path) {
    let entries = match read_repo_config(config_path) {
        Ok(entries) => entries,
        Err(error) => report_config_error("read configuration", error),
    };
    if ctx.json_mode {
        let rendered: Vec<serde_json::Value> = entries
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "key": entry.dotted_key(),
                    "value": entry.value(),
                })
            })
            .collect();
        print_json(&rendered);
        return;
    }
    for entry in entries {
        match entry.value() {
            Some(value) => println!("{}={}", entry.dotted_key(), value),
            None => println!("{}", entry.dotted_key()),
        }
    }
}

fn assert_secret_key_unreadable(key: &ConfigKey) {
    if is_secret_conf_key(key.section(), key.subsection(), key.name()) {
        reject(
            CliTag::AUTHORITY_BREACH,
            "core.authoritysecret is protected and cannot be read via 'taxis config'",
        );
    }
}

/// Prints the last value for one key; a bare key prints an empty line and an absent key exits 1.
fn run_get(config_path: &std::path::Path, spec: &str) {
    let key = resolve_key(spec);
    assert_secret_key_unreadable(&key);
    let stored = match read_repo_value(config_path, &key) {
        Ok(stored) => stored,
        Err(error) => report_config_error("read configuration", error),
    };
    match stored {
        Some(value) => println!("{value}"),
        None => exit(EXIT_REJECTED),
    }
}

/// Prints every value for one key in file order; no match exits 1 like git --get-all.
fn run_get_all(config_path: &std::path::Path, spec: &str) {
    let key = resolve_key(spec);
    assert_secret_key_unreadable(&key);
    let entries = match read_repo_config(config_path) {
        Ok(entries) => entries,
        Err(error) => report_config_error("read configuration", error),
    };
    let mut found = false;
    for entry in entries.iter().filter(|entry| entry.key() == &key) {
        println!("{}", entry.value().unwrap_or_default());
        found = true;
    }
    if !found {
        exit(EXIT_REJECTED);
    }
}

/// Writes one entry, reporting a verification failure with its dedicated tag.
fn run_set(
    ctx: &CliContext,
    target: (&std::path::Path, &str),
    assignment: (&str, ConfigWriteMode),
) {
    let (config_path, spec) = target;
    let (value, mode) = assignment;
    let key = resolve_key(spec);
    super::repo_mode::reject_if_immutable_mode_config(key.section(), key.subsection(), key.name());
    if is_secret_conf_key(key.section(), key.subsection(), key.name()) {
        if let Err(err) = fg_core::models::AuthoritySecret::from_hex(value) {
            reject(
                CliTag::ERROR,
                format!("invalid core.authoritysecret format: {err}"),
            );
        }
        if fg_gate::authority::read_core_authority_secret(&ctx.git_dir).is_some()
            && fg_gate::authority::verify_human_authority(&ctx.git_dir, None).is_err()
        {
            reject(
                CliTag::AUTHORITY_BREACH,
                "overwriting pinned core.authoritysecret requires verified human authority",
            );
        }
    }
    validate_conflict_mode(&key, value);
    if let Err(error) = set_repo_value(config_path, &key, value, mode) {
        report_config_error("write configuration", error);
    }
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "status": "updated",
            "key": key.to_dotted(),
            "value": value,
        }));
    }
}

/// Removes matching entries; nothing removed exits 5 so callers see git's --unset contract.
fn run_unset(ctx: &CliContext, target: (&std::path::Path, &str), literal: Option<&str>) {
    let (config_path, spec) = target;
    let key = resolve_key(spec);
    super::repo_mode::reject_if_immutable_mode_config(key.section(), key.subsection(), key.name());
    if is_secret_conf_key(key.section(), key.subsection(), key.name())
        && fg_gate::authority::read_core_authority_secret(&ctx.git_dir).is_some()
        && fg_gate::authority::verify_human_authority(&ctx.git_dir, None).is_err()
    {
        reject(
            CliTag::AUTHORITY_BREACH,
            "unsetting pinned core.authoritysecret requires verified human authority",
        );
    }
    let removed = match unset_repo_value(config_path, &key, literal) {
        Ok(removed) => removed,
        Err(error) => report_config_error("write configuration", error),
    };
    if removed == 0 {
        exit(EXIT_NO_MATCH);
    }
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "status": "unset",
            "key": key.to_dotted(),
            "removed": removed,
        }));
    }
}

/// Terminates with EXIT_FATAL, tagging a failed self-verification so operators can spot it.
fn report_config_error(action: &str, error: ConfigError) -> ! {
    match error {
        ConfigError::Verify(detail) => {
            let is_diag = fg_core::diagnostics::is_diagnostic_mode();
            if is_diag {
                eprintln!("[CONFIG_WRITE_INVALID] {detail}");
            } else {
                eprintln!("error: configuration verification failed: {detail}");
            }
            exit(EXIT_REJECTED)
        }
        ConfigError::InvalidKey(detail) => reject(CliTag::ERROR, detail),
        ConfigError::Io(io_error) => fail_io(action, io_error),
    }
}
