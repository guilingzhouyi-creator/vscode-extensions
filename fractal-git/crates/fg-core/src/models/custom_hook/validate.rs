//! Module: fg-core::models::custom_hook::validate — Runtime Security Validation for Custom Hooks
//! File Path: crates/fg-core/src/models/custom_hook/validate.rs
//! Architecture Role: Enforces kernel execution safety boundaries for `CustomHookRuntime`,
//!   blocking shell-eval bypasses, drive-relative paths, `.taxis` escapes, and sensitive env leaks.

use crate::error::{FractalError, FractalResult};

use super::{
    CustomHookRuntime, DeclarativeRuleKind, MAX_CUSTOM_HOOK_ARGS, MAX_CUSTOM_HOOK_ENV_KEYS,
};

pub(super) fn validate_runtime(hook_id: &str, runtime: &CustomHookRuntime) -> FractalResult<()> {
    match runtime {
        CustomHookRuntime::InProcessDeclarative {
            kind,
            pattern,
            limit,
        } => {
            if *kind != DeclarativeRuleKind::MaxFileBytes && pattern.trim().is_empty() {
                return Err(FractalError::PolicyViolation(format!(
                    "custom hook '{hook_id}' declarative rule requires a non-empty pattern"
                )));
            }
            if *kind == DeclarativeRuleKind::MaxFileBytes && *limit == 0 {
                return Err(FractalError::PolicyViolation(format!(
                    "custom hook '{hook_id}' max-file-bytes limit must be > 0"
                )));
            }
            Ok(())
        }
        CustomHookRuntime::ConstrainedCommand {
            program,
            args,
            pinned_path,
            pinned_sm3,
            allowed_env_keys,
        } => validate_constrained_command(
            hook_id,
            program,
            args,
            (pinned_path.as_deref(), pinned_sm3.as_ref()),
            allowed_env_keys,
        ),
        CustomHookRuntime::WasmReserved => Ok(()),
    }
}

fn validate_constrained_command(
    hook_id: &str,
    program: &str,
    args: &[String],
    pin: (Option<&str>, Option<&[u8; 32]>),
    allowed_env_keys: &[String],
) -> FractalResult<()> {
    let (pinned_path, pinned_sm3) = pin;
    let trimmed = program.trim();
    if trimmed.is_empty()
        || trimmed.contains(['\0', '\n', '\r', ';', '|', '&', '`', '$', '>', '<', ':'])
        || trimmed.contains("..")
        || has_taxis_component(trimmed)
    {
        return Err(FractalError::PolicyViolation(format!(
            "custom hook '{hook_id}' program '{program}' violates execution safety boundary"
        )));
    }
    if pinned_path.is_some() != pinned_sm3.is_some() {
        return Err(FractalError::PolicyViolation(format!(
            "custom hook '{hook_id}' must specify pinned_path and pinned_sm3 together"
        )));
    }
    if let Some(pin_rel) = pinned_path {
        validate_pinned_path(hook_id, pin_rel)?;
    }
    if is_forbidden_shell_program(trimmed) {
        if pinned_sm3.is_none() || pinned_path.is_none() {
            return Err(FractalError::PolicyViolation(format!(
                "custom hook '{hook_id}' cannot invoke shell interpreter '{trimmed}' without pinned_path and pinned_sm3"
            )));
        }
        for arg in args {
            if is_inline_eval_arg(arg) {
                return Err(err_inline_eval_flag(hook_id, trimmed, arg));
            }
        }
    }
    if args.len() > MAX_CUSTOM_HOOK_ARGS {
        return Err(FractalError::PolicyViolation(format!(
            "custom hook '{hook_id}' arg count ({}) exceeds ceiling {MAX_CUSTOM_HOOK_ARGS}",
            args.len()
        )));
    }
    if allowed_env_keys.len() > MAX_CUSTOM_HOOK_ENV_KEYS {
        return Err(FractalError::PolicyViolation(format!(
            "custom hook '{hook_id}' env key count ({}) exceeds ceiling {MAX_CUSTOM_HOOK_ENV_KEYS}",
            allowed_env_keys.len()
        )));
    }
    for key in allowed_env_keys {
        if is_forbidden_env_key(key) {
            return Err(err_forbidden_env_key(hook_id, key));
        }
    }
    Ok(())
}

fn validate_pinned_path(hook_id: &str, pin_rel: &str) -> FractalResult<()> {
    let trimmed = pin_rel.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || pin_rel.contains(['\0', '\n', '\r', ':'])
        || pin_rel.contains("..")
        || has_taxis_component(trimmed)
    {
        return Err(FractalError::PolicyViolation(format!(
            "custom hook '{hook_id}' pinned_path '{pin_rel}' violates execution safety boundary"
        )));
    }
    Ok(())
}

fn has_taxis_component(raw_path: &str) -> bool {
    raw_path
        .split(['/', '\\'])
        .any(|segment| segment.eq_ignore_ascii_case(".taxis"))
}

fn is_inline_eval_arg(arg: &str) -> bool {
    let token = arg.trim();
    token.eq_ignore_ascii_case("-c")
        || token.eq_ignore_ascii_case("-e")
        || token.eq_ignore_ascii_case("/c")
        || token.eq_ignore_ascii_case("/k")
        || token.eq_ignore_ascii_case("-command")
        || token.eq_ignore_ascii_case("-encodedcommand")
        || token.eq_ignore_ascii_case("-enc")
}

#[cold]
fn err_inline_eval_flag(hook_id: &str, program: &str, flag: &str) -> FractalError {
    FractalError::PolicyViolation(format!(
        "custom hook '{hook_id}' shell program '{program}' cannot pass inline eval flag '{flag}'"
    ))
}

#[cold]
fn err_forbidden_env_key(hook_id: &str, key: &str) -> FractalError {
    FractalError::PolicyViolation(format!(
        "custom hook '{hook_id}' is forbidden from forwarding sensitive env key '{key}'"
    ))
}

/// Identifies bare shell interpreters prohibited unless explicitly pinned by SM3 digest and path.
#[must_use]
pub fn is_forbidden_shell_program(program: &str) -> bool {
    let trimmed = program.trim();
    let base = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    base.ends_with(".bat")
        || base.ends_with(".cmd")
        || matches!(
            base.as_str(),
            "sh" | "sh.exe"
                | "bash"
                | "bash.exe"
                | "zsh"
                | "zsh.exe"
                | "dash"
                | "dash.exe"
                | "ksh"
                | "ksh.exe"
                | "cmd"
                | "cmd.exe"
                | "powershell"
                | "powershell.exe"
                | "pwsh"
                | "pwsh.exe"
                | "wsl"
                | "wsl.exe"
                | "cscript"
                | "cscript.exe"
                | "wscript"
                | "wscript.exe"
        )
}

/// Identifies sensitive credential or loader environment variables forbidden in custom hooks.
#[must_use]
pub fn is_forbidden_env_key(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    upper.is_empty()
        || matches!(
            upper.as_str(),
            "TAXIS_AUTHORITY_SECRET"
                | "LD_PRELOAD"
                | "LD_LIBRARY_PATH"
                | "DYLD_INSERT_LIBRARIES"
                | "PYTHONSTARTUP"
                | "PYTHONPATH"
                | "NODE_OPTIONS"
                | "RUSTC_WRAPPER"
                | "BASH_ENV"
                | "GIT_SSH_COMMAND"
                | "COMSPEC"
                | "PATHEXT"
        )
        || upper.contains("SECRET")
        || upper.contains("TOKEN")
        || upper.contains("PASSWORD")
        || upper.contains("PRIVATE_KEY")
        || upper.contains("API_KEY")
        || upper.contains("ACCESS_KEY")
        || upper.contains("CREDENTIAL")
        || upper.contains("AUTH")
        || upper.contains("BEARER")
        || upper.starts_with("SSH_")
        || upper.starts_with("GPG_")
        || upper.starts_with("AWS_")
}

#[cfg(test)]
mod tests {
    use super::validate_pinned_path;

    #[test]
    fn validate_pinned_path_rejects_leading_separators() {
        assert!(validate_pinned_path("hook1", "scripts/check.sh").is_ok());
        assert!(validate_pinned_path("hook1", "/etc/passwd").is_err());
        assert!(validate_pinned_path("hook1", "\\Windows\\System32\\cmd.exe").is_err());
        assert!(validate_pinned_path("hook1", "  /leading/space").is_err());
    }
}
