//! Module: taxis_cmd::cli_authority — HMAC Authority Issue & Verification Handlers
//! File Path: src/bin/taxis_cmd/cli_authority.rs
//! Architecture Role: Handles `taxis authority {issue, verify}` for human gate credentials.
//! Dependencies & Triggers: Dispatched via `registry_middle` and re-exported by `cli_root`.
//! Responsibilities: Validate existing tokens before minting scoped credentials and emit JSON.
//! Exit Semantics & Design Rationale: Fails closed with `CliTag::AUTHORITY_BREACH` on errors.

use fg_core::models::current_unix_seconds;
use fg_gate::authority::{resolve_authority_secret, verify_human_authority};
use fractal_git::constants::cli::CliTag;

use super::common::{find_arg_value, print_json, reject, CliContext};

pub(crate) fn handle_authority(ctx: &CliContext) {
    let action = ctx.args.first().map(String::as_str).unwrap_or("help");
    match action {
        "issue" => issue_authority(ctx),
        "verify" => verify_authority(ctx),
        "help" | "-h" | "--help" => println!(
            "Usage: taxis authority <action>\n  \
             issue  --subject <name> [--ttl <seconds>]  Mint a human authority token\n  \
             verify --token <credential>                Verify a token against the local secret"
        ),
        other => reject(
            CliTag::ERROR,
            format!("unknown authority action '{other}'; use 'issue' or 'verify'"),
        ),
    }
}

fn issue_authority(ctx: &CliContext) {
    let secret = verify_human_authority(&ctx.git_dir, find_arg_value(&ctx.args, &["--token"]))
        .unwrap_or_else(|secret_err| {
            reject(
                CliTag::AUTHORITY_BREACH,
                format!("authority verification failed: {secret_err}"),
            )
        });
    let subject = find_arg_value(&ctx.args, &["--subject"])
        .unwrap_or_else(|| reject(CliTag::ERROR, "authority issue requires --subject <name>"));
    let ttl_secs = match find_arg_value(&ctx.args, &["--ttl"])
        .unwrap_or("3600")
        .parse::<u64>()
    {
        Ok(ttl) if ttl > 0 => ttl,
        _ => reject(
            CliTag::ERROR,
            "--ttl must be a positive integer number of seconds",
        ),
    };
    let now_secs = current_unix_seconds();
    let token = match secret.issue(subject, ttl_secs, now_secs) {
        Ok(token) => token,
        Err(issue_err) => reject(
            CliTag::AUTHORITY_BREACH,
            format!("authority issue failed: {issue_err}"),
        ),
    };
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "authority issue",
            "token": token,
            "subject": subject,
            "issued_at": now_secs,
            "expires_at": now_secs.saturating_add(i64::try_from(ttl_secs).unwrap_or(i64::MAX)),
        }));
        return;
    }
    println!("{token}");
}

fn verify_authority(ctx: &CliContext) {
    let secret = resolve_authority_secret(&ctx.git_dir).unwrap_or_else(|secret_err| {
        reject(
            CliTag::AUTHORITY_BREACH,
            format!("authority secret unavailable: {secret_err}"),
        )
    });
    let token = find_arg_value(&ctx.args, &["--token"]).unwrap_or_else(|| {
        reject(
            CliTag::ERROR,
            "authority verify requires --token <credential>",
        )
    });
    let claims = match secret.verify(token, current_unix_seconds()) {
        Ok(claims) => claims,
        Err(verify_err) => reject(
            CliTag::AUTHORITY_BREACH,
            format!("authority verify failed: {verify_err}"),
        ),
    };
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "authority verify",
            "valid": true,
            "subject": claims.subject,
            "issued_at": claims.issued_at,
            "expires_at": claims.expires_at,
        }));
        return;
    }
    println!(
        "valid: subject={} issued_at={} expires_at={}",
        claims.subject, claims.issued_at, claims.expires_at
    );
}
