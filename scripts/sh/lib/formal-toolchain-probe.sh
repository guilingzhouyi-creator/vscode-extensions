#!/usr/bin/env bash
# ==============================================================================
# 模块归属: 工程效能与形式化验证门禁 (Tooling · Formal Toolchain Probe)
# 文件路径: scripts/sh/lib/formal-toolchain-probe.sh
# 架构定位: 形式化验证工具链探测与遥测记录库 (Bash 点源库)
# 依赖与触发: 触发方: scripts/sh/verify-formal.sh | 上游: gate-runtime.sh | 下游: rustup/cargo
# 职责说明: 提供日志输出、毫秒计时、Miri/Kani 探测、Doctor 体检与 JSON 结果行落盘能力
# 退出语义与设计依据: 无独立退出码（点源库，探测与执行函数通过返回状态传递成功/失败）
# ==============================================================================
set -euo pipefail

log_info() {
    if [[ "$JSON_MODE" -eq 0 ]]; then
        printf '%s\n' "$*"
    fi
}

now_ms() {
    "$NODE_BIN" -e 'process.stdout.write(String(Date.now()))'
}

resolve_miri_toolchain() {
    if [[ -n "${FORMAL_MIRI_TOOLCHAIN:-}" ]]; then
        printf '%s' "$FORMAL_MIRI_TOOLCHAIN"
        return 0
    fi
    local tc
    tc="$(rustup toolchain list 2>/dev/null | awk '{print $1}' | grep -E '^nightly' | head -n 1 || true)"
    printf '%s' "$tc"
}

collect_toolchain_status() {
    CARGO_VER=""
    if [[ -n "${CARGO_BIN:-}" ]]; then
        CARGO_VER=$("$CARGO_BIN" --version 2>/dev/null | head -n 1 || true)
    fi

    MIRI_TC="$(resolve_miri_toolchain)"
    MIRI_OK=0
    MIRI_VER=""
    if [[ -n "${CARGO_BIN:-}" && -n "$MIRI_TC" ]]; then
        if MIRI_VER=$("$CARGO_BIN" "+$MIRI_TC" miri --version 2>/dev/null | head -n 1); then
            MIRI_OK=1
        fi
    fi

    KANI_OK=0
    KANI_VER=""
    CBMC_VER=""
    if command -v cargo-kani >/dev/null 2>&1; then
        KANI_RAW="$(cargo kani --version 2>/dev/null || true)"
        KANI_VER="$(printf '%s\n' "$KANI_RAW" | sed -n '1p')"
        CBMC_VER="$(printf '%s\n' "$KANI_RAW" | sed -n '2p')"
        KANI_OK=1
    fi
}

run_formal_doctor() {
    local total_end_ms dur_ms doc_ok=0
    total_end_ms="$(now_ms)"
    dur_ms=$((total_end_ms - TOTAL_START_MS))
    if [[ -n "${CARGO_BIN:-}" && "$MIRI_OK" -eq 1 && "$KANI_OK" -eq 1 ]]; then
        doc_ok=1
    fi
    if [[ "$JSON_MODE" -eq 1 ]]; then
        "$NODE_BIN" -e '
            const [ok, cargoVer, miriOk, miriTc, miriVer, kaniOk, kaniVer, cbmcVer, durMs] = process.argv.slice(1);
            process.stdout.write(JSON.stringify({
                ok: ok === "1",
                mode: "doctor",
                toolchains: {
                    cargoOk: Boolean(cargoVer),
                    cargoVersion: cargoVer,
                    miriOk: miriOk === "1",
                    miriToolchain: miriTc,
                    miriVersion: miriVer,
                    kaniOk: kaniOk === "1",
                    kaniVersion: kaniVer,
                    cbmcVersion: cbmcVer
                },
                results: [],
                totalDurationMs: Number(durMs)
            }, null, 2) + "\n");
        ' "$doc_ok" "$CARGO_VER" "$MIRI_OK" "$MIRI_TC" "$MIRI_VER" "$KANI_OK" "$KANI_VER" "$CBMC_VER" "$dur_ms"
    else
        log_info "=== Formal Verification Toolchain Doctor ==="
        log_info "  Cargo : ${CARGO_VER:-missing}"
        log_info "  Miri  : ok=$MIRI_OK (${MIRI_TC:-none} / ${MIRI_VER:-missing})"
        log_info "  Kani  : ok=$KANI_OK (${KANI_VER:-missing} / ${CBMC_VER:-missing})"
    fi
    [[ "$doc_ok" -eq 1 ]] || return 1
    return 0
}

record_result() {
    local scope_name="$1" stage_name="$2" target_name="$3" status="$4" dur_ms="$5" detail="$6"
    "$NODE_BIN" -e '
        const [s, st, t, status, dur, detail] = process.argv.slice(1);
        process.stdout.write(JSON.stringify({ scope: s, stage: st, target: t, status, durationMs: Number(dur), detail }) + "\n");
    ' "$scope_name" "$stage_name" "$target_name" "$status" "$dur_ms" "$detail" >> "$RESULTS_FILE"
}

run_and_record() {
    local scope_name="$1" stage_name="$2" target_name="$3" work_dir="$4"
    shift 4
    local t0 t1 dur out="" rc=0
    t0="$(now_ms)"
    if [[ "$JSON_MODE" -eq 1 ]]; then
        out="$(cd "$work_dir" && "$@" 2>&1)" || rc=$?
    else
        (cd "$work_dir" && "$@") || rc=$?
    fi
    t1="$(now_ms)"
    dur=$((t1 - t0))
    if [[ "$rc" -eq 0 ]]; then
        record_result "$scope_name" "$stage_name" "$target_name" "PASS" "$dur" "ok"
        return 0
    fi
    record_result "$scope_name" "$stage_name" "$target_name" "FAIL" "$dur" "${out:-exit $rc}"
    OVERALL_OK=0
    return 1
}
