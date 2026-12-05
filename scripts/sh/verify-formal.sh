#!/usr/bin/env bash
# ==============================================================================
# 模块归属: 工程效能与形式化验证门禁 (Tooling · Unified Formal Verification Runner)
# 文件路径: scripts/sh/verify-formal.sh
# 架构定位: 跨工作区集中式形式化验证 Runner (DST / Property / Loom / Miri / Kani)
# 依赖与触发: 消费 scripts/common/formal-toolchain-manifest.json、gate-runtime.sh 与 formal-toolchain-probe.sh
# 职责说明: 解析 CLI 参数、执行 Doctor 体检或调度五阶段形式化验证并生成汇总报告
# 退出语义与设计依据: 退出码: 0=全部选定阶段通过(含 --doctor 体检或 --help); 非0=失败或缺少必选工具
# ==============================================================================
set -euo pipefail

PROFILE="full"
SCOPE="all"
ONLY=""
SKIP_MIRI=0
SKIP_KANI=0
DOCTOR=0
JSON_MODE=0

show_help() {
    cat <<'EOF'
用法: bash scripts/sh/verify-formal.sh [选项]
选项:
  --profile <fast|full>              fast=DST+Property+Loom; full=全五阶段(默认 full)
  --scope <all|fractal-git|auto-refactor> 选择目标 Cargo 工作区(默认 all)
  --only <stage1,stage2>             仅运行指定阶段 (dst,proptest,loom,miri,kani)
  --skip-miri                        显式跳过 Miri 阶段
  --skip-kani                        显式跳过 Kani 阶段
  --doctor                           执行只读形式化工具链健康检查
  --json                             输出单一机器可读 JSON 报告
  --help                             显示帮助信息
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --profile) PROFILE="${2:-}"; shift 2 ;;
        --scope) SCOPE="${2:-}"; shift 2 ;;
        --only) ONLY="${2:-}"; shift 2 ;;
        --skip-miri) SKIP_MIRI=1; shift ;;
        --skip-kani) SKIP_KANI=1; shift ;;
        --doctor) DOCTOR=1; shift ;;
        --json) JSON_MODE=1; shift ;;
        --help|-h) show_help; exit 0 ;;
        *) echo "Unknown option: $1" >&2; exit 1 ;;
    esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
MANIFEST_FILE="$REPO_ROOT/scripts/common/formal-toolchain-manifest.json"
GATE_RUNTIME_SH="$REPO_ROOT/scripts/sh/lib/gate-runtime.sh"
PROBE_LIB_SH="$REPO_ROOT/scripts/sh/lib/formal-toolchain-probe.sh"

for req_file in "$MANIFEST_FILE" "$GATE_RUNTIME_SH" "$PROBE_LIB_SH"; do
    if [[ ! -f "$req_file" ]]; then
        echo "Missing required formal verification dependency: $req_file" >&2
        exit 1
    fi
done

GATE_SUPPRESS="$JSON_MODE"
GATE_ROOT_DIR="$REPO_ROOT"
# shellcheck source=scripts/sh/lib/gate-runtime.sh
. "$GATE_RUNTIME_SH"
# shellcheck source=scripts/sh/lib/formal-toolchain-probe.sh
. "$PROBE_LIB_SH"
gate_resolve_runtime_bins

if [[ -z "${NODE_BIN:-}" ]]; then
    echo "node is required to parse $MANIFEST_FILE" >&2
    exit 1
fi

TOTAL_START_MS="$(now_ms)"
collect_toolchain_status

if [[ "$DOCTOR" -eq 1 ]]; then
    run_formal_doctor || exit 1
    exit 0
fi

if [[ -z "${CARGO_BIN:-}" ]]; then
    echo "cargo toolchain could not be resolved." >&2
    exit 1
fi

SELECTED_STAGES=$("$NODE_BIN" -e 'const [p,o]=process.argv.slice(1);const v=new Set(["dst","proptest","loom","miri","kani"]);const l=o?o.split(",").map(s=>s.trim().toLowerCase()).filter(Boolean):(p==="fast"?["dst","proptest","loom"]:["dst","proptest","loom","miri","kani"]);for(const s of l){if(!v.has(s)){console.error("Unknown stage: "+s);process.exit(2);}}process.stdout.write(l.join(" "));' "$PROFILE" "$ONLY")
SELECTED_SCOPES=$("$NODE_BIN" -e 'const s=process.argv[1];if(s==="all")process.stdout.write("fractal-git auto-refactor");else if(s==="fractal-git"||s==="auto-refactor")process.stdout.write(s);else{console.error("Unknown scope: "+s);process.exit(2);}' "$SCOPE")

MIRI_FLAGS_DEFAULT="$("$NODE_BIN" -e 'const m = require(process.argv[1]); process.stdout.write(m.defaults.miriFlags);' "$MANIFEST_FILE")"
KANI_FORMAT="$("$NODE_BIN" -e 'const m = require(process.argv[1]); process.stdout.write(m.defaults.kaniOutputFormat);' "$MANIFEST_FILE")"
KANI_TIMEOUT="$("$NODE_BIN" -e 'const m = require(process.argv[1]); process.stdout.write(String(m.defaults.kaniHarnessTimeoutSec));' "$MANIFEST_FILE")"
KANI_MAX_JOBS="$("$NODE_BIN" -e 'const m = require(process.argv[1]); process.stdout.write(String(m.defaults.kaniMaxJobs));' "$MANIFEST_FILE")"

CPU_CORES="$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)"
AVAIL_JOBS=$(( CPU_CORES > 1 ? CPU_CORES - 1 : 1 ))
KANI_JOBS="${FORMAL_KANI_JOBS:-$(( AVAIL_JOBS < KANI_MAX_JOBS ? AVAIL_JOBS : KANI_MAX_JOBS ))}"

RESULTS_FILE="$(mktemp)"
cleanup_tmp() {
    rm -f "$RESULTS_FILE"
}
trap cleanup_tmp EXIT

OVERALL_OK=1

for scope_name in $SELECTED_SCOPES; do
    MANIFEST_REL="$("$NODE_BIN" -e 'const m = require(process.argv[1]); process.stdout.write(m.scopes[process.argv[2]].manifest);' "$MANIFEST_FILE" "$scope_name")"
    MANIFEST_ABS="$REPO_ROOT/$MANIFEST_REL"
    SCOPE_DIR="$(dirname "$MANIFEST_ABS")"

    for stage in $SELECTED_STAGES; do
        case "$stage" in
            dst)
                while IFS=$'\t' read -r pkg test_name; do
                    [[ -n "$pkg" ]] || continue
                    log_info "=== [$scope_name / dst] $pkg --test $test_name ==="
                    run_and_record "$scope_name" "dst" "${pkg}::${test_name}" "$SCOPE_DIR" \
                        "$CARGO_BIN" test --manifest-path "$MANIFEST_ABS" -p "$pkg" --test "$test_name" || break 2
                done < <("$NODE_BIN" -e 'for (const x of require(process.argv[1]).scopes[process.argv[2]].dst) console.log(x.package + "\t" + x.test);' "$MANIFEST_FILE" "$scope_name")
                ;;
            proptest)
                while IFS= read -r test_name; do
                    [[ -n "$test_name" ]] || continue
                    log_info "=== [$scope_name / proptest] --test $test_name ==="
                    run_and_record "$scope_name" "proptest" "$test_name" "$SCOPE_DIR" \
                        "$CARGO_BIN" test --manifest-path "$MANIFEST_ABS" --test "$test_name" || break 2
                done < <("$NODE_BIN" -e 'for (const x of require(process.argv[1]).scopes[process.argv[2]].proptest) console.log(x.test);' "$MANIFEST_FILE" "$scope_name")
                ;;
            loom)
                while IFS=$'\t' read -r pkg test_name; do
                    [[ -n "$pkg" ]] || continue
                    log_info "=== [$scope_name / loom] $pkg --test $test_name (--cfg loom) ==="
                    run_and_record "$scope_name" "loom" "${pkg}::${test_name}" "$SCOPE_DIR" \
                        env RUSTFLAGS="--cfg loom" "$CARGO_BIN" test --manifest-path "$MANIFEST_ABS" -p "$pkg" --test "$test_name" || break 2
                done < <("$NODE_BIN" -e 'for (const x of require(process.argv[1]).scopes[process.argv[2]].loom) console.log(x.package + "\t" + x.test);' "$MANIFEST_FILE" "$scope_name")
                ;;
            miri)
                HAS_MIRI="$("$NODE_BIN" -e 'console.log(require(process.argv[1]).scopes[process.argv[2]].miri.length)' "$MANIFEST_FILE" "$scope_name")"
                if [[ "$HAS_MIRI" -gt 0 ]]; then
                    if [[ "$SKIP_MIRI" -eq 1 ]]; then
                        log_info "SKIPPED (by --skip-miri): [$scope_name / miri]"
                        record_result "$scope_name" "miri" "$scope_name" "SKIPPED" 0 "Skipped via --skip-miri"
                    elif [[ "$MIRI_OK" -ne 1 ]]; then
                        record_result "$scope_name" "miri" "$scope_name" "FAIL" 0 "Miri toolchain unavailable"
                        OVERALL_OK=0
                        break 2
                    else
                        USE_MIRIFLAGS="${MIRIFLAGS:-$MIRI_FLAGS_DEFAULT}"
                        while IFS=$'\t' read -r pkg tgt flt; do
                            [[ -n "$pkg" ]] || continue
                            fdesc="${flt:-<all>}"
                            log_info "=== [$scope_name / miri] (+$MIRI_TC) $pkg --$tgt $fdesc ==="
                            if [[ -n "$flt" ]]; then
                                run_and_record "$scope_name" "miri" "${pkg}::${fdesc}" "$SCOPE_DIR" \
                                    env MIRIFLAGS="$USE_MIRIFLAGS" "$CARGO_BIN" "+$MIRI_TC" miri test --manifest-path "$MANIFEST_ABS" -p "$pkg" "--$tgt" "$flt" || break 3
                            else
                                run_and_record "$scope_name" "miri" "${pkg}::${fdesc}" "$SCOPE_DIR" \
                                    env MIRIFLAGS="$USE_MIRIFLAGS" "$CARGO_BIN" "+$MIRI_TC" miri test --manifest-path "$MANIFEST_ABS" -p "$pkg" "--$tgt" || break 3
                            fi
                        done < <("$NODE_BIN" -e 'for (const x of require(process.argv[1]).scopes[process.argv[2]].miri) console.log(x.package + "\t" + x.target + "\t" + (x.filter || ""));' "$MANIFEST_FILE" "$scope_name")
                    fi
                fi
                ;;
            kani)
                HAS_KANI="$("$NODE_BIN" -e 'console.log(require(process.argv[1]).scopes[process.argv[2]].kani.length)' "$MANIFEST_FILE" "$scope_name")"
                if [[ "$HAS_KANI" -gt 0 ]]; then
                    if [[ "$SKIP_KANI" -eq 1 ]]; then
                        log_info "SKIPPED (by --skip-kani): [$scope_name / kani]"
                        record_result "$scope_name" "kani" "$scope_name" "SKIPPED" 0 "Skipped via --skip-kani"
                    elif [[ "$KANI_OK" -ne 1 ]]; then
                        record_result "$scope_name" "kani" "$scope_name" "FAIL" 0 "cargo-kani unavailable"
                        OVERALL_OK=0
                        break 2
                    else
                        while IFS= read -r pkg; do
                            [[ -n "$pkg" ]] || continue
                            log_info "=== [$scope_name / kani] -p $pkg (-j $KANI_JOBS) ==="
                            run_and_record "$scope_name" "kani" "$pkg" "$SCOPE_DIR" \
                                env CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/formal-kani-target/$scope_name}" \
                                cargo kani --manifest-path "$MANIFEST_ABS" -p "$pkg" -j "$KANI_JOBS" --output-format "$KANI_FORMAT" -Z unstable-options --harness-timeout "${KANI_TIMEOUT}s" || break 3
                        done < <("$NODE_BIN" -e 'for (const x of require(process.argv[1]).scopes[process.argv[2]].kani) console.log(x.package);' "$MANIFEST_FILE" "$scope_name")
                    fi
                fi
                ;;
        esac
    done
    [[ "$OVERALL_OK" -eq 1 ]] || break
done

TOTAL_END_MS="$(now_ms)"
TOTAL_DUR_MS=$((TOTAL_END_MS - TOTAL_START_MS))

if [[ "$JSON_MODE" -eq 1 ]]; then
    "$NODE_BIN" -e 'const fs=require("fs");const [ok,profile,scope,stages,cargoVer,miriOk,miriTc,miriVer,kaniOk,kaniVer,durMs,resFile]=process.argv.slice(1);const lines=fs.readFileSync(resFile,"utf8").split(/\r?\n/).filter(Boolean).map(l=>JSON.parse(l));process.stdout.write(JSON.stringify({ok:ok==="1",profile,scope,stages:stages.split(" ").filter(Boolean),toolchains:{cargoVersion:cargoVer,miriOk:miriOk==="1",miriToolchain:miriTc,miriVersion:miriVer,kaniOk:kaniOk==="1",kaniVersion:kaniVer},results:lines,totalDurationMs:Number(durMs)},null,2)+"\n");' "$OVERALL_OK" "$PROFILE" "$SCOPE" "$SELECTED_STAGES" "$CARGO_VER" "$MIRI_OK" "$MIRI_TC" "$MIRI_VER" "$KANI_OK" "$KANI_VER" "$TOTAL_DUR_MS" "$RESULTS_FILE"
else
    if [[ "$OVERALL_OK" -eq 1 ]]; then
        log_info "Formal verification suite PASSED (${TOTAL_DUR_MS}ms)."
    else
        log_info "Formal verification suite FAILED (${TOTAL_DUR_MS}ms)."
    fi
fi

[[ "$OVERALL_OK" -eq 1 ]] || exit 1
exit 0
