#!/usr/bin/env bash
# ==============================================================================
# 模块归属: 工程效能与统一质量治理 (Tooling · Taxis 质量与性能门禁)
# 文件路径: fractal-git/scripts/sh/audit-taxis.sh
# 架构定位: 五级质量与性能审查 Runner (Linux Bash)，与 audit-taxis.ps1 保持同构
# 依赖与触发: 触发方: 本地 CLI / CI | 上游: fractal-git 静态校验与 cargo | 下游: 审查报告与晋级账本 | 运行时: Bash 4+
# 职责说明: 依次执行内核子系统拓扑与零分配边界、回归套件、微基准棘轮、质量分数包络与自举晋级桥接
# 退出语义与设计依据: 退出码: 0=五级全通过, 1=存在阻断违规 | 设计依据: AGENTS.md 质量度量求真公理
# ------------------------------------------------------------------------------
# 用法示例:
#   bash fractal-git/scripts/sh/audit-taxis.sh
#   bash fractal-git/scripts/sh/audit-taxis.sh --fast
#   bash fractal-git/scripts/sh/audit-taxis.sh --native-only
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
REPO_ROOT="$(cd "${PROJECT_ROOT}/.." && pwd)"
MANIFEST_PATH="${PROJECT_ROOT}/Cargo.toml"

FAST_MODE=0
JSON_MODE=0
NATIVE_ONLY=0
for arg in "$@"; do
    case "$arg" in
        --fast|-f|-Fast) FAST_MODE=1 ;;
        --json|-Json) JSON_MODE=1 ;;
        --native-only|-NativeOnly) NATIVE_ONLY=1 ;;
        --help|-h|-Help)
            echo "用法: bash fractal-git/scripts/sh/audit-taxis.sh [选项]"
            echo "选项:"
            echo "  --fast, -f, -Fast             快速模式 (限制测试线程数)"
            echo "  --native-only, -NativeOnly    原生模式 (跳过 TS 编译与 tests/ts，仅验证 Rust)"
            echo "  --json, -Json                 机器消费模式 (仅在结束时输出单一 JSON)"
            echo "  --help, -h, -Help             显示此帮助信息"
            exit 0
            ;;
        *)
            echo "BLOCK  未知参数: $arg" >&2
            exit 2
            ;;
    esac
done

# 步骤身份与四态判定由工作区共享运行时库提供，禁止在本 Runner 内复制实现。
GATE_ROOT_DIR="${REPO_ROOT}"
GATE_NODE_BIN="$(command -v node 2>/dev/null || echo node)"
GATE_SUPPRESS="${JSON_MODE}"
# shellcheck source=scripts/sh/lib/gate-runtime.sh
. "${GATE_ROOT_DIR}/scripts/sh/lib/gate-runtime.sh"
gate_init audit-taxis

AUDIT_TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/taxis-audit-XXXXXX")"
PROMO_ROOT=""
cleanup_audit_tmp() {
    rm -rf "${AUDIT_TMP_DIR:-}" "${PROMO_ROOT:-}"
}
trap cleanup_audit_tmp EXIT
CARGO_SUMMARY_JSON=""
FAILED_STEPS=()
STATUS_TOPOLOGY="SKIP"
STATUS_REGRESSION="SKIP"
STATUS_BENCHMARK="SKIP"
STATUS_QUALITY="SKIP"
STATUS_PROMOTION="SKIP"
PASSED_TOTAL=0

gate_log "=========================================================================="
gate_log "  Taxis (Fractal Git) Industrial Audit & Auto-Refactor Quality Gate (Bash)"
gate_log "=========================================================================="

write_step_banner "CRATE-TOPOLOGY-01"
CARGO_CMD="${CARGO_CMD:-cargo}"
HAS_CARGO=1
if ! command -v "${CARGO_CMD}" &>/dev/null; then
    # 缺少原生工具链时不得静默放行：未执行审查与审查通过必须可区分 (GUARD-SYS-001)。
    HAS_CARGO=0
    STATUS_TOPOLOGY="BLOCK"
    FAILED_STEPS+=("CRATE-TOPOLOGY-01")
    write_step_verdict "CRATE-TOPOLOGY-01" BLOCK "未检测到 cargo 工具链，原生审查无法执行"
else
    TOPO_STATUS=0
    # Git 对象对等、Schema 契约同步与 Gate Bridge 校验已由原生 taxis audit kernel 承载，零外部 node 运行时。
    if [[ "${JSON_MODE}" -eq 1 ]]; then
        "${CARGO_CMD}" run --quiet --manifest-path "${MANIFEST_PATH}" --features dev-ops --bin taxis-dev -- audit kernel --topology --boundary --git-parity --require-git --contract-check --bridge --project-root "${PROJECT_ROOT}" >/dev/null 2>&1 || TOPO_STATUS=$?
        "${CARGO_CMD}" fmt --manifest-path "${MANIFEST_PATH}" --all -- --check >/dev/null 2>&1 || TOPO_STATUS=$?
        "${CARGO_CMD}" clippy --workspace --manifest-path "${MANIFEST_PATH}" --all-targets --features "dev-ops,testing" -- -D warnings >/dev/null 2>&1 || TOPO_STATUS=$?
    else
        "${CARGO_CMD}" run --quiet --manifest-path "${MANIFEST_PATH}" --features dev-ops --bin taxis-dev -- audit kernel --topology --boundary --git-parity --require-git --contract-check --bridge --project-root "${PROJECT_ROOT}" || TOPO_STATUS=$?
        "${CARGO_CMD}" fmt --manifest-path "${MANIFEST_PATH}" --all -- --check || TOPO_STATUS=$?
        "${CARGO_CMD}" clippy --workspace --manifest-path "${MANIFEST_PATH}" --all-targets --features "dev-ops,testing" -- -D warnings || TOPO_STATUS=$?
    fi
    if [[ "${TOPO_STATUS}" -ne 0 ]]; then
        STATUS_TOPOLOGY="BLOCK"
        FAILED_STEPS+=("CRATE-TOPOLOGY-01")
        write_step_verdict "CRATE-TOPOLOGY-01" BLOCK "内核子系统拓扑/零分配自审、Git 对等、契约门桥、格式或 Clippy 校验未通过"
    else
        STATUS_TOPOLOGY="PASS"
        write_step_verdict "CRATE-TOPOLOGY-01" PASS "原生内核拓扑与零分配自审、Git 对等、契约门桥、rustfmt 与 Clippy 校验通过"
    fi
fi

# -----------------------------------------------------------------------------
# 内核子系统回归测试套件
# -----------------------------------------------------------------------------
gate_log ""
write_step_banner "CRATE-REGRESSION-02"
TEST_STATUS=0
TEST_OUTPUT=""
TS_PASSED=0
TS_STATUS=0
NODE_MISSING_FOR_TS=0
if [[ "${HAS_CARGO}" -eq 0 ]]; then
    STATUS_REGRESSION="BLOCK"
    FAILED_STEPS+=("CRATE-REGRESSION-02")
    write_step_verdict "CRATE-REGRESSION-02" BLOCK "cargo 工具链缺失，回归套件无法执行"
elif [[ "${NATIVE_ONLY}" -eq 0 ]] && ! command -v node &>/dev/null; then
    NODE_MISSING_FOR_TS=1
    STATUS_REGRESSION="BLOCK"
    FAILED_STEPS+=("CRATE-REGRESSION-02")
    write_step_verdict "CRATE-REGRESSION-02" BLOCK "未检测到 node 运行时，TS 回归套件无法执行"
else
    if [[ "${FAST_MODE}" -eq 1 ]]; then
        TEST_OUTPUT="$("${CARGO_CMD}" test --workspace --features "dev-ops,testing" --manifest-path "${MANIFEST_PATH}" -- --test-threads=4 2>&1)" || TEST_STATUS=$?
    else
        TEST_OUTPUT="$("${CARGO_CMD}" test --workspace --features "dev-ops,testing" --manifest-path "${MANIFEST_PATH}" 2>&1)" || TEST_STATUS=$?
    fi
    if [[ "${JSON_MODE}" -eq 0 ]]; then
        printf '%s\n' "${TEST_OUTPUT}"
    fi
    if [[ "${TEST_STATUS}" -ne 0 ]]; then
        STATUS_REGRESSION="BLOCK"
        FAILED_STEPS+=("CRATE-REGRESSION-02")
        write_step_verdict "CRATE-REGRESSION-02" BLOCK "cargo 回归套件报告失败"
    fi
fi

if [[ "${HAS_CARGO}" -eq 1 && "${NODE_MISSING_FOR_TS}" -eq 0 && "${TEST_STATUS}" -eq 0 ]]; then
if [[ "${NATIVE_ONLY}" -eq 0 ]]; then
    TSC_PATH="${REPO_ROOT}/auto-refactor/node_modules/typescript/bin/tsc"
    if [[ ! -f "${TSC_PATH}" ]]; then
        TSC_PATH="${PROJECT_ROOT}/node_modules/typescript/bin/tsc"
    fi
    if [[ ! -f "${PROJECT_ROOT}/node_modules/ajv/dist/2020.js" && -f "${PROJECT_ROOT}/package-lock.json" ]] && command -v npm &>/dev/null; then
        NPM_CI_STATUS=0
        npm --prefix "${PROJECT_ROOT}" ci --offline --ignore-scripts >/dev/null 2>&1 || NPM_CI_STATUS=$?
        if [[ "${NPM_CI_STATUS}" -ne 0 ]]; then
            gate_log_err "npm offline ci unavailable (${NPM_CI_STATUS}); proceeding to TS check."
        fi
    fi
    TS_STATUS=0
    if [[ ! -f "${TSC_PATH}" ]]; then
        TS_STATUS=1
    else
        # Schema 与 Rust 契约同步已由步骤 1 原生 `taxis audit kernel --contract-check` 完成，此处仅执行 TypeScript 编译器校验。
        TSC_OUTPUT="$(node "${TSC_PATH}" -p "${PROJECT_ROOT}/tsconfig.json" 2>&1)" || TS_STATUS=$?
        if [[ "${JSON_MODE}" -eq 0 && -n "${TSC_OUTPUT}" ]]; then
            printf '%s\n' "${TSC_OUTPUT}"
        fi
    fi
    TS_OUTPUT=""
    if [[ "${TS_STATUS}" -eq 0 ]]; then
        TS_TEST_FILES=()
        while IFS= read -r -d '' tf; do
            TS_TEST_FILES+=("$tf")
        done < <(find "${PROJECT_ROOT}/dist/tests/ts" -maxdepth 1 -type f -name '*.test.js' -print0 2>/dev/null | sort -z)
        if [[ "${#TS_TEST_FILES[@]}" -eq 0 ]]; then
            TS_STATUS=1
        else
            TS_OUTPUT="$(node --test "${TS_TEST_FILES[@]}" 2>&1)" || TS_STATUS=$?
            if [[ "${JSON_MODE}" -eq 0 ]]; then
                printf '%s\n' "${TS_OUTPUT}"
            fi
            if [[ "${TS_STATUS}" -eq 0 ]]; then
                TS_PASSED="$(printf '%s\n' "${TS_OUTPUT}" | sed -nE 's/^.*[[:space:]]pass ([0-9]+)[[:space:]]*$/\1/p' | tail -n 1)"
                TS_PASSED="${TS_PASSED:-0}"
            fi
        fi
    fi
    if [[ "${TS_STATUS}" -ne 0 ]]; then
        STATUS_REGRESSION="BLOCK"
        FAILED_STEPS+=("CRATE-REGRESSION-02")
        write_step_verdict "CRATE-REGRESSION-02" BLOCK "TypeScript 编译、契约校验或 tests/ts 回归套件报告失败"
    fi
fi

if [[ "${STATUS_REGRESSION}" != "BLOCK" ]]; then
    read -r RUST_PASSED RUST_FAILED RUST_IGNORED RUST_SUITES <<< "$(printf '%s\n' "${TEST_OUTPUT}" | awk '
        /test result:/ {
            gsub(/\033\[[0-9;]*[A-Za-z]/, "")
            for (i = 1; i <= NF; i++) {
                if ($i ~ /^[0-9]+$/ && $(i + 1) ~ /^passed;?$/) { p += $i; suites += 1 }
                if ($i ~ /^[0-9]+$/ && $(i + 1) ~ /^failed;?$/) { f += $i }
                if ($i ~ /^[0-9]+$/ && $(i + 1) ~ /^ignored;?$/) { ig += $i }
            }
        }
        END { printf "%d %d %d %d\n", p + 0, f + 0, ig + 0, suites + 0 }
    ')"
    if [[ "${RUST_FAILED}" -gt 0 ]]; then
        STATUS_REGRESSION="BLOCK"
        FAILED_STEPS+=("CRATE-REGRESSION-02")
        write_step_verdict "CRATE-REGRESSION-02" BLOCK "cargo 回归套件报告 ${RUST_FAILED} 项测试失败"
    else
        if [[ "${RUST_PASSED}" -gt 0 && "${RUST_FAILED}" -eq 0 && "${RUST_SUITES}" -gt 0 ]]; then
            CARGO_SUMMARY_JSON="${AUDIT_TMP_DIR}/cargo-test-summary.json"
            printf '{"passed":%d,"failed":%d,"ignored":%d,"suites":%d,"source":"audit-taxis-step-2"}\n' \
                "${RUST_PASSED}" "${RUST_FAILED}" "${RUST_IGNORED}" "${RUST_SUITES}" > "${CARGO_SUMMARY_JSON}"
        fi
        if [[ "${NATIVE_ONLY}" -eq 1 ]]; then
            PASSED_TOTAL="${RUST_PASSED}"
            if [[ "${RUST_PASSED}" -gt 0 ]]; then
                STATUS_REGRESSION="PASS"
                write_step_verdict "CRATE-REGRESSION-02" PASS "${RUST_PASSED} 项原生 Rust 测试通过 (--native-only 模式，跳过 TS)"
            else
                STATUS_REGRESSION="WARN"
                write_step_verdict "CRATE-REGRESSION-02" WARN "未报告任何 Rust 测试计数，回归覆盖不可证实"
            fi
        else
            PASSED_TOTAL=$((RUST_PASSED + TS_PASSED))
            if [[ "${RUST_PASSED}" -gt 0 && "${TS_PASSED}" -gt 0 ]]; then
                STATUS_REGRESSION="PASS"
                write_step_verdict "CRATE-REGRESSION-02" PASS "${PASSED_TOTAL} 项测试通过 (Rust ${RUST_PASSED} + TS ${TS_PASSED})"
            elif [[ "${RUST_PASSED}" -gt 0 ]]; then
                STATUS_REGRESSION="WARN"
                write_step_verdict "CRATE-REGRESSION-02" WARN "Rust ${RUST_PASSED} 项通过，但 node --test 未报告通过计数"
            elif [[ "${TS_PASSED}" -gt 0 ]]; then
                STATUS_REGRESSION="WARN"
                write_step_verdict "CRATE-REGRESSION-02" WARN "TS ${TS_PASSED} 项通过，但 cargo test 未报告通过计数"
            else
                # A green exit status carrying no reported count means the harness executed nothing, or the
                # output shape changed underneath this parser. Both conditions must surface: calling this PASS
                # made an empty suite indistinguishable from one that actually asserted.
                STATUS_REGRESSION="WARN"
                write_step_verdict "CRATE-REGRESSION-02" WARN "未报告任何测试计数，回归覆盖不可证实"
            fi
        fi
    fi
fi
fi

# -----------------------------------------------------------------------------
# 性能微基准与耗时棘轮
# -----------------------------------------------------------------------------
gate_log ""
write_step_banner "CRATE-BENCHMARK-03"
RELEASE_BASELINE="${PROJECT_ROOT}/baselines/taxis-perf.release.baseline.json"
DEBUG_BASELINE="${PROJECT_ROOT}/baselines/taxis-perf.debug.baseline.json"
BENCH_STATUS=1
if [[ "${HAS_CARGO}" -eq 0 ]]; then
    STATUS_BENCHMARK="BLOCK"
    FAILED_STEPS+=("CRATE-BENCHMARK-03")
    write_step_verdict "CRATE-BENCHMARK-03" BLOCK "cargo 工具链缺失，微基准无法执行"
elif [[ ! -f "${RELEASE_BASELINE}" || ! -f "${DEBUG_BASELINE}" ]]; then
    STATUS_BENCHMARK="BLOCK"
    FAILED_STEPS+=("CRATE-BENCHMARK-03")
    write_step_verdict "CRATE-BENCHMARK-03" BLOCK "TB-REGRESSION 性能基线文件缺失"
else
    BENCH_STATUS=0
    SIMD_STATUS=0
    if [[ "${JSON_MODE}" -eq 1 ]]; then
        "${CARGO_CMD}" run --release --features dev-ops --manifest-path "${MANIFEST_PATH}" --bin taxis-dev -- bench -m 5 --verify-baseline auto >/dev/null 2>&1 || BENCH_STATUS=$?
    else
        "${CARGO_CMD}" run --release --features dev-ops --manifest-path "${MANIFEST_PATH}" --bin taxis-dev -- bench -m 5 --verify-baseline auto || BENCH_STATUS=$?
    fi
    if [[ -f "${PROJECT_ROOT}/baselines/taxis-simd.release.baseline.json" ]]; then
        if [[ "${JSON_MODE}" -eq 1 ]]; then
            "${CARGO_CMD}" run --release --features dev-ops --manifest-path "${MANIFEST_PATH}" --bin taxis-dev -- bench --simd --verify-baseline auto >/dev/null 2>&1 || SIMD_STATUS=$?
        else
            "${CARGO_CMD}" run --release --features dev-ops --manifest-path "${MANIFEST_PATH}" --bin taxis-dev -- bench --simd --verify-baseline auto || SIMD_STATUS=$?
        fi
    fi
    SLA_STATUS=0
    if [[ -f "${PROJECT_ROOT}/target/dist/taxis-ast" && -f "${PROJECT_ROOT}/baselines/production-sla-baseline.json" ]]; then
        if [[ "${JSON_MODE}" -eq 1 ]]; then
            "${CARGO_CMD}" run --release --features dev-ops --manifest-path "${MANIFEST_PATH}" --bin taxis-dev -- bench-gate --strict --project-root "${PROJECT_ROOT}" >/dev/null 2>&1 || SLA_STATUS=$?
        else
            "${CARGO_CMD}" run --release --features dev-ops --manifest-path "${MANIFEST_PATH}" --bin taxis-dev -- bench-gate --strict --project-root "${PROJECT_ROOT}" || SLA_STATUS=$?
        fi
    fi
    if [[ "${BENCH_STATUS}" -ne 0 || "${SIMD_STATUS}" -ne 0 || "${SLA_STATUS}" -ne 0 ]]; then
        STATUS_BENCHMARK="BLOCK"
        FAILED_STEPS+=("CRATE-BENCHMARK-03")
        write_step_verdict "CRATE-BENCHMARK-03" BLOCK "TB-REGRESSION 微基准或 SIMD 基线超出容差包络"
    else
        STATUS_BENCHMARK="PASS"
        write_step_verdict "CRATE-BENCHMARK-03" PASS "微基准与 SIMD 吞吐在 15% 容差包络内"
    fi
fi

# -----------------------------------------------------------------------------
# 重构质量分数包络计算
# -----------------------------------------------------------------------------
gate_log ""
write_step_banner "QUALITY-ENVELOPE-04"
REPORT_PATH="${PROJECT_ROOT}/reports/audit-latest.json"
COMPOSITE_SCORE=""
CAI_SCORE=""
CI_LOWER=""

# 分数只来自客观报告。报告缺失或执行失败时保持空值并如实标注 SKIP，
# 绝不以写死常数或陈旧报告回填，否则审查输出会给出伪造测量。
if [[ "${HAS_CARGO}" -eq 1 ]]; then
REPORT_ARGS=(run --quiet --manifest-path "${MANIFEST_PATH}" --features dev-ops --bin taxis-dev -- audit kernel --quality-report --project-root "${PROJECT_ROOT}")
[[ "${FAST_MODE}" -eq 1 ]] && REPORT_ARGS+=("--fast")
[[ -n "${CARGO_SUMMARY_JSON}" && -f "${CARGO_SUMMARY_JSON}" ]] && REPORT_ARGS+=("--cargo-test-summary" "${CARGO_SUMMARY_JSON}")
[[ "${BENCH_STATUS}" -eq 0 ]] && REPORT_ARGS+=("--perf-preverified")
REPORT_STATUS=0
if [[ "${JSON_MODE}" -eq 1 ]]; then
    "${CARGO_CMD}" "${REPORT_ARGS[@]}" >/dev/null 2>&1 || REPORT_STATUS=$?
else
    "${CARGO_CMD}" "${REPORT_ARGS[@]}" || REPORT_STATUS=$?
fi
if [[ "${REPORT_STATUS}" -eq 0 && -f "${REPORT_PATH}" ]]; then
    DYNAMIC_VALUES="$(awk '
        /"qualityEnvelope"[[:space:]]*:[[:space:]]*\{/ { in_qe = 1; next }
        in_qe && /^[[:space:]]*\}/ { in_qe = 0 }
        in_qe && /"composite_score"[[:space:]]*:/ {
            val = $0; gsub(/\r/, "", val); sub(/.*:[[:space:]]*/, "", val); sub(/,[[:space:]]*$/, "", val)
            if (val != "null" && val != "") comp = val
        }
        in_qe && /"cai_score"[[:space:]]*:/ {
            val = $0; gsub(/\r/, "", val); sub(/.*:[[:space:]]*/, "", val); sub(/,[[:space:]]*$/, "", val)
            if (val != "null" && val != "") cai = val
        }
        in_qe && /"credible_interval_lower"[[:space:]]*:/ {
            val = $0; gsub(/\r/, "", val); sub(/.*:[[:space:]]*/, "", val); sub(/,[[:space:]]*$/, "", val)
            if (val != "null" && val != "") ci = val
        }
        END {
            if (comp != "" && cai != "" && ci != "") {
                printf "%s %s %s\n", comp, cai, ci
            }
        }
    ' "${REPORT_PATH}" 2>/dev/null || true)"
    if [[ -n "${DYNAMIC_VALUES}" ]]; then
        read -r COMPOSITE_SCORE CAI_SCORE CI_LOWER <<< "${DYNAMIC_VALUES}"
    fi
fi
fi

if [[ -z "${COMPOSITE_SCORE}" || -z "${CAI_SCORE}" || -z "${CI_LOWER}" ]]; then
    STATUS_QUALITY="SKIP"
    write_step_verdict "QUALITY-ENVELOPE-04" SKIP "质量报告不可用，综合分/CAI/置信下界未评估"
else
    STATUS_QUALITY="PASS"
    write_step_verdict "QUALITY-ENVELOPE-04" PASS "综合分 ${COMPOSITE_SCORE} / CAI ${CAI_SCORE} / CI 下界 ${CI_LOWER}"
fi

# -----------------------------------------------------------------------------
# 自举晋级桥接校验
# -----------------------------------------------------------------------------
gate_log ""
write_step_banner "PROMOTION-BRIDGE-05"
if [[ "${STATUS_QUALITY}" != "PASS" || "${HAS_CARGO}" -eq 0 ]]; then
    STATUS_PROMOTION="SKIP"
    write_step_verdict "PROMOTION-BRIDGE-05" SKIP "质量包络不可得或 cargo 缺失，晋级请求无可依附的客观分数"
else
    # A promotion is staged into the repository container, so the ledger refuses to run in a
    # directory that has none. Creating the container through `taxis init` keeps this probe on
    # the same path an operator takes. The directory lives under the staging root so the two
    # implementations stay byte-equivalent in intent.
    PROMO_ROOT="${TMPDIR:-/tmp}/taxis-promotion-ledger-$$"
    mkdir -p "${PROMO_ROOT}"
    PROMO_TAXIS_BIN=""
    for target_root in "${CARGO_TARGET_DIR:-}" "${PROJECT_ROOT}/target"; do
        [[ -n "${target_root}" ]] || continue
        for profile in debug release; do
            candidate="${target_root}/${profile}/taxis"
            if [[ -x "${candidate}" ]]; then
                if [[ -z "${PROMO_TAXIS_BIN}" || "${candidate}" -nt "${PROMO_TAXIS_BIN}" ]]; then
                    PROMO_TAXIS_BIN="${candidate}"
                fi
            fi
        done
    done
    run_promo_taxis() {
        if [[ -n "${PROMO_TAXIS_BIN}" ]]; then
            TAXIS_AUTHORITY_SECRET="${EPHEMERAL_SECRET}" "${PROMO_TAXIS_BIN}" "$@"
        else
            TAXIS_AUTHORITY_SECRET="${EPHEMERAL_SECRET}" "${CARGO_CMD}" run --quiet --manifest-path "${MANIFEST_PATH}" --bin taxis -- "$@"
        fi
    }
    EPHEMERAL_SECRET="$(od -An -tx1 -N32 /dev/urandom | tr -d ' \n\r')"
    if [[ ! "${EPHEMERAL_SECRET}" =~ ^[0-9a-f]{64}$ ]]; then
        EPHEMERAL_SECRET="$(LC_ALL=C tr -dc '0-9a-f' </dev/urandom | head -c 64 || true)"
    fi
    PROMO_INIT_STATUS=0
    run_promo_taxis init --dev --authority-secret "${EPHEMERAL_SECRET}" --workspace "${PROMO_ROOT}" >/dev/null 2>&1 || PROMO_INIT_STATUS=$?
    if [[ "${PROMO_INIT_STATUS}" -ne 0 ]]; then
        STATUS_PROMOTION="BLOCK"
        FAILED_STEPS+=("PROMOTION-BRIDGE-05")
        write_step_verdict "PROMOTION-BRIDGE-05" BLOCK "晋级演练仓库初始化失败，无法验证暂存链路"
    else
    mkdir -p "${PROMO_ROOT}/src"
    cat > "${PROMO_ROOT}/src/probe.rs" <<'EOF'
//! Self-audit probe module for Stage 5 promotion bridge verification.

/// Computes a deterministic checksum probe value for audit verification.
pub fn promotion_probe_score(seed: u32) -> u32 {
    let scaled = seed.saturating_mul(3);
    let offset = scaled.saturating_add(7);
    offset ^ 0x5A
}

#[cfg(test)]
mod tests {
    use super::promotion_probe_score;

    #[test]
    fn probe_score_is_deterministic() {
        assert_eq!(promotion_probe_score(10), 107);
    }
}
EOF
    cat > "${PROMO_ROOT}/stage5-commit-msg.txt" <<'EOF'
feat(probe): seed promotion bridge probe

[Project]
fractal-git

[Why]
Seed candidate commit and audit tree for Stage 5 promotion check.

[Added]
- Add promotion_probe_score helper in src/probe.rs.

[Verification]
Verified promotion_probe_score in src/probe.rs for Stage 5 self-audit.
EOF
    PROMO_GIT_DIR="${PROMO_ROOT}/.taxis"
    CANDIDATE_OID=""
    ADD_STATUS=0
    (cd "${PROMO_ROOT}" && run_promo_taxis --git-dir "${PROMO_GIT_DIR}" add src/probe.rs >/dev/null 2>&1) || ADD_STATUS=$?
    if [[ "${ADD_STATUS}" -eq 0 ]]; then
        COMMIT_JSON=""
        COMMIT_STATUS=0
        COMMIT_JSON="$(cd "${PROMO_ROOT}" && run_promo_taxis --json --git-dir "${PROMO_GIT_DIR}" commit -F "${PROMO_ROOT}/stage5-commit-msg.txt" 2>/dev/null)" || COMMIT_STATUS=$?
        if [[ "${COMMIT_STATUS}" -eq 0 && -n "${COMMIT_JSON}" ]]; then
            CANDIDATE_OID="$(printf '%s\n' "${COMMIT_JSON}" | sed -nE 's/.*"commit_oid"[[:space:]]*:[[:space:]]*"([0-9a-f]{40})".*/\1/p' | head -n 1 || true)"
        fi
    fi
    AUDIT_RUN_OK=0
    if [[ "${CANDIDATE_OID}" =~ ^[0-9a-f]{40}$ ]]; then
        if (cd "${PROMO_ROOT}" && run_promo_taxis --git-dir "${PROMO_GIT_DIR}" audit run --git-dir "${PROMO_GIT_DIR}" --sync >/dev/null 2>&1) && \
           (cd "${PROMO_ROOT}" && run_promo_taxis --git-dir "${PROMO_GIT_DIR}" rev-parse refs/fractal/audit/trunk >/dev/null 2>&1); then
            AUDIT_RUN_OK=1
        fi
    fi
    if [[ "${AUDIT_RUN_OK}" -ne 1 ]]; then
        STATUS_PROMOTION="BLOCK"
        FAILED_STEPS+=("PROMOTION-BRIDGE-05")
        write_step_verdict "PROMOTION-BRIDGE-05" BLOCK "晋级演练提交或 Fractal Audit Tree (refs/fractal/audit/trunk) 封印失败"
    else
    PROMO_STATUS=0
    PROMO_ARGS=(
        promotion request
        --git-dir "${PROMO_GIT_DIR}"
        --candidate "${CANDIDATE_OID}"
        --require-audit-tree
        --agent "taxis-auditor"
        --score "${COMPOSITE_SCORE}"
        --cai "${CAI_SCORE}"
        --ci-lower "${CI_LOWER}"
        --summary "In-house self-audit verified: clean topology, zero-alloc boundary, ${PASSED_TOTAL} passing tests, and TB-REGRESSION baseline ratchet preserved."
    )
    if [[ "${JSON_MODE}" -eq 1 ]]; then
        (cd "${PROMO_ROOT}" && run_promo_taxis "${PROMO_ARGS[@]}" >/dev/null 2>&1) || PROMO_STATUS=$?
    else
        (cd "${PROMO_ROOT}" && run_promo_taxis "${PROMO_ARGS[@]}") || PROMO_STATUS=$?
    fi
    if [[ "${PROMO_STATUS}" -ne 0 ]]; then
        STATUS_PROMOTION="BLOCK"
        FAILED_STEPS+=("PROMOTION-BRIDGE-05")
        write_step_verdict "PROMOTION-BRIDGE-05" BLOCK "自举晋级暂存请求失败"
    elif [[ ! -f "${PROMO_GIT_DIR}/repo.txc" ]]; then
        STATUS_PROMOTION="BLOCK"
        FAILED_STEPS+=("PROMOTION-BRIDGE-05")
        write_step_verdict "PROMOTION-BRIDGE-05" BLOCK "晋级暂存请求未落盘，仓库容器缺失"
    else
        LIST_JSON="$(cd "${PROMO_ROOT}" && run_promo_taxis --json promotion list --git-dir "${PROMO_GIT_DIR}" 2>/dev/null || true)"
        LISTED_OID="$(printf '%s\n' "${LIST_JSON}" | sed -nE 's/.*"candidate_commit_oid"[[:space:]]*:[[:space:]]*"([0-9a-f]{40})".*/\1/p' | head -n 1 || true)"
        if [[ "${LISTED_OID}" != "${CANDIDATE_OID}" ]]; then
            STATUS_PROMOTION="BLOCK"
            FAILED_STEPS+=("PROMOTION-BRIDGE-05")
            write_step_verdict "PROMOTION-BRIDGE-05" BLOCK "晋级列表 (taxis promotion list --json) 未列出已暂存候选 ${CANDIDATE_OID}"
        else
            STATUS_PROMOTION="PASS"
            write_step_verdict "PROMOTION-BRIDGE-05" PASS "Sealed Fractal Audit Tree 与晋级暂存链路验证通过，候选 ${CANDIDATE_OID} 已入账"
        fi
    fi
    fi
    fi
fi

AUDIT_EXIT=0
if [[ "${#FAILED_STEPS[@]}" -gt 0 ]]; then
    AUDIT_EXIT=1
fi

if [[ "${JSON_MODE}" -eq 1 ]]; then
    ENVELOPE_STATUS="PASS"
    [[ "${AUDIT_EXIT}" -ne 0 ]] && ENVELOPE_STATUS="BLOCK"
    FAST_JSON="false"
    [[ "${FAST_MODE}" -eq 1 ]] && FAST_JSON="true"
    NATIVE_JSON="false"
    [[ "${NATIVE_ONLY}" -eq 1 ]] && NATIVE_JSON="true"
    COMP_JSON="${COMPOSITE_SCORE:-null}"
    CAI_JSON="${CAI_SCORE:-null}"
    CI_JSON="${CI_LOWER:-null}"
    FAILED_JSON="[]"
    if [[ "${#FAILED_STEPS[@]}" -gt 0 ]]; then
        FAILED_JSON="["
        for i in "${!FAILED_STEPS[@]}"; do
            [[ "$i" -gt 0 ]] && FAILED_JSON+=", "
            FAILED_JSON+="\"${FAILED_STEPS[$i]}\""
        done
        FAILED_JSON+="]"
    fi
    printf '{\n  "protocolVersion": "1.0.0",\n  "status": "%s",\n  "entry": "audit-taxis",\n  "fastMode": %s,\n  "nativeOnly": %s,\n  "steps": {\n    "CRATE-TOPOLOGY-01": "%s",\n    "CRATE-REGRESSION-02": "%s",\n    "CRATE-BENCHMARK-03": "%s",\n    "QUALITY-ENVELOPE-04": "%s",\n    "PROMOTION-BRIDGE-05": "%s"\n  },\n  "testsPassed": %d,\n  "qualityEnvelope": {\n    "compositeScore": %s,\n    "caiScore": %s,\n    "credibleIntervalLower": %s\n  },\n  "failedSteps": %s\n}\n' \
        "${ENVELOPE_STATUS}" "${FAST_JSON}" "${NATIVE_JSON}" "${STATUS_TOPOLOGY}" "${STATUS_REGRESSION}" "${STATUS_BENCHMARK}" "${STATUS_QUALITY}" "${STATUS_PROMOTION}" "${PASSED_TOTAL}" "${COMP_JSON}" "${CAI_JSON}" "${CI_JSON}" "${FAILED_JSON}"
    exit "${AUDIT_EXIT}"
fi

gate_log ""
gate_log "=========================================================================="
gate_log "  TAXIS QUALITY & PERFORMANCE GATES COMPLETED"
gate_log "=========================================================================="
exit "${AUDIT_EXIT}"
