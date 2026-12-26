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
use super::workflow_state::require_native_container;

/// Explicit configuration storage target: either a repository directory (TAXC `CONF` on write,
/// or read-only `<common_dir>/config` fallback on external `.git`) or a standalone INI file
/// (`--file <path>` / `--global`).
#[derive(Clone, Copy)]
pub(crate) enum ConfigTarget<'a> {
    RepoDir(&'a Path),
    File(&'a Path),
}

enum ResolvedConfigTarget {
    RepoDir(PathBuf),
    File(PathBuf),
}

impl ResolvedConfigTarget {
    fn as_target(&self) -> ConfigTarget<'_> {
        match self {
            Self::RepoDir(dir) => ConfigTarget::RepoDir(dir.as_path()),
            Self::File(path) => ConfigTarget::File(path.as_path()),
        }
    }
}

fn native_container_in_repo(repo_dir: &Path) -> Option<PathBuf> {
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

/// Reads all user-visible configuration entries from `repo.txc` `CONF` or an external INI file.
pub(crate) fn read_repo_config(target: ConfigTarget<'_>) -> Result<Vec<ConfigEntry>, ConfigError> {
    let external_path = match target {
        ConfigTarget::RepoDir(repo_dir) => {
            if let Some(container) = native_container_in_repo(repo_dir) {
                let conf =
                    RepoDocument::load_conf_section(&container).map_err(map_native_config_err)?;
                let mut out = Vec::with_capacity(conf.entries().len());
                for entry in conf.entries() {
                    if is_internal_conf_section(&entry.section)
                        || is_secret_conf_key(
                            &entry.section,
                            entry.subsection.as_deref(),
                            &entry.name,
                        )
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
            super::repo_view_locate::resolve_common_dir(repo_dir).join("config")
        }
        ConfigTarget::File(path) => path.to_path_buf(),
    };
    Ok(read_config(&external_path)?
        .into_iter()
        .filter(|entry| {
            let key = entry.key();
            !is_secret_conf_key(key.section(), key.subsection(), key.name())
        })
        .collect())
}

/// Reads the last value for `key` from `repo.txc` `CONF` or an external INI file.
pub(crate) fn read_repo_value(
    target: ConfigTarget<'_>,
    key: &ConfigKey,
) -> Result<Option<String>, ConfigError> {
    if is_secret_conf_key(key.section(), key.subsection(), key.name()) {
        return Ok(None);
    }
    let external_path = match target {
        ConfigTarget::RepoDir(repo_dir) => {
            if let Some(container) = native_container_in_repo(repo_dir) {
                if is_internal_conf_section(key.section()) {
                    return Ok(None);
                }
                let conf =
                    RepoDocument::load_conf_section(&container).map_err(map_native_config_err)?;
                return Ok(conf
                    .get(key.section(), key.subsection(), key.name())
                    .map(str::to_owned));
            }
            super::repo_view_locate::resolve_common_dir(repo_dir).join("config")
        }
        ConfigTarget::File(path) => path.to_path_buf(),
    };
    read_value(&external_path, key)
}

/// Updates one key in `repo.txc` `CONF` (refusing bare `.git` writes) or an explicit INI file.
pub(crate) fn set_repo_value(
    target: ConfigTarget<'_>,
    key: &ConfigKey,
    value: &str,
    mode: ConfigWriteMode,
) -> Result<(), ConfigError> {
    match target {
        ConfigTarget::RepoDir(repo_dir) => {
            let container =
                require_native_container(repo_dir, "config").map_err(ConfigError::InvalidKey)?;
            RepoDocument::update_conf_atomic(&container, |conf| match mode {
                ConfigWriteMode::Replace => {
                    conf.set(key.section(), key.subsection(), key.name(), value)
                }
                ConfigWriteMode::Add => {
                    conf.add(key.section(), key.subsection(), key.name(), value)
                }
            })
            .map_err(map_native_config_err)
        }
        ConfigTarget::File(config_path) => {
            if let Some(parent) = config_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            set_value(config_path, key, value, mode)
        }
    }
}

/// Unsets matching entries in `repo.txc` `CONF` (refusing bare `.git` writes) or an explicit INI file.
pub(crate) fn unset_repo_value(
    target: ConfigTarget<'_>,
    key: &ConfigKey,
    literal: Option<&str>,
) -> Result<usize, ConfigError> {
    match target {
        ConfigTarget::RepoDir(repo_dir) => {
            let container =
                require_native_container(repo_dir, "config").map_err(ConfigError::InvalidKey)?;
            RepoDocument::update_conf_atomic(&container, |conf| {
                Ok(conf.unset(key.section(), key.subsection(), key.name(), literal))
            })
            .map_err(map_native_config_err)
        }
        ConfigTarget::File(config_path) => {
            if let Some(parent) = config_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            unset_value(config_path, key, literal)
        }
    }
}

/// Container-aware section-spec config writer.
pub(crate) fn write_config_entry(
    target: ConfigTarget<'_>,
    section_spec: &str,
    name: &str,
    value: &str,
) -> std::io::Result<()> {
    let key = ConfigKey::from_section_spec(section_spec, name)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidInput, err.to_string()))?;
    set_repo_value(target, &key, value, ConfigWriteMode::Replace)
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

/// Resolves the effective target configuration location.
fn resolve_config_target(
    ctx: &CliContext,
    is_global: bool,
    explicit_file: Option<PathBuf>,
) -> ResolvedConfigTarget {
    if let Some(file) = explicit_file {
        return ResolvedConfigTarget::File(file);
    }
    if is_global {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let global_path = home
            .map(|h| h.join(".gitconfig"))
            .unwrap_or_else(|| PathBuf::from(".gitconfig"));
        return ResolvedConfigTarget::File(global_path);
    }
    ResolvedConfigTarget::RepoDir(ctx.git_dir.clone())
}

/// Dispatches the 'taxis config' command.
pub fn handle_config(ctx: &CliContext) {
    let (action, resolved) = parse_action(ctx);
    let target = resolved.as_target();
    match action {
        ConfigAction::List => run_list(ctx, target),
        ConfigAction::Get(spec) => run_get(target, &spec),
        ConfigAction::GetAll(spec) => run_get_all(target, &spec),
        ConfigAction::Set { spec, value, mode } => run_set(ctx, (target, &spec), (&value, mode)),
        ConfigAction::Unset { spec, literal } => {
            run_unset(ctx, (target, &spec), literal.as_deref())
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

/// Parses the argument vector into one [ConfigAction] and target.
fn parse_action(ctx: &CliContext) -> (ConfigAction, ResolvedConfigTarget) {
    let flags = parse_config_flags(&ctx.args);
    let resolved = resolve_config_target(ctx, flags.is_global, flags.explicit_file.clone());
    let action = build_config_action(&flags);
    (action, resolved)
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
fn run_list(ctx: &CliContext, target: ConfigTarget<'_>) {
    let entries = match read_repo_config(target) {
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
fn run_get(target: ConfigTarget<'_>, spec: &str) {
    let key = resolve_key(spec);
    assert_secret_key_unreadable(&key);
    let stored = match read_repo_value(target, &key) {
        Ok(stored) => stored,
        Err(error) => report_config_error("read configuration", error),
    };
    match stored {
        Some(value) => println!("{value}"),
        None => exit(EXIT_REJECTED),
    }
}

/// Prints every value for one key in file order; no match exits 1 like git --get-all.
fn run_get_all(target: ConfigTarget<'_>, spec: &str) {
    let key = resolve_key(spec);
    assert_secret_key_unreadable(&key);
    let entries = match read_repo_config(target) {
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
    binding: (ConfigTarget<'_>, &str),
    assignment: (&str, ConfigWriteMode),
) {
    let (target, spec) = binding;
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
    if let Err(error) = set_repo_value(target, &key, value, mode) {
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
fn run_unset(ctx: &CliContext, binding: (ConfigTarget<'_>, &str), literal: Option<&str>) {
    let (target, spec) = binding;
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
    let removed = match unset_repo_value(target, &key, literal) {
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
