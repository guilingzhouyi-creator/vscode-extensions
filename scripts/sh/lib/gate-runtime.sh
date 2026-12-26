#!/usr/bin/env bash
# ==============================================================================
# 模块归属: 工程效能与统一质量治理 (Tooling · 门禁运行时基础库)
# 文件路径: scripts/sh/lib/gate-runtime.sh
# 架构定位: 门禁共享运行时库 (Bash，由各门禁 Runner 点源加载)
# 依赖与触发: 触发方: pre-commit-gate.sh / pre-push-gate.sh / commit-msg-gate.sh / audit-all.sh / audit-taxis.sh
#             上游: scripts/common/gate-step-registry.json
#             下游: 各门禁的步骤横幅、四态判定与看门狗超时诊断
#             运行时: Bash 4+
# 职责说明: 提供步骤身份解析、四态判定渲染、抑制式输出与带诊断快照的超时等待四项能力，
#           使步骤身份、状态词表与超时处置在全部门禁中只有一份实现
# 退出语义与设计依据: 无独立退出码（点源库，未登记步骤标识直接返回非零）
#   设计依据: 步骤身份必须单源；五处复制同一份登记表解析器会让序号与规则归因在任一处漂移
#   呈现依据: 协议层状态词恒为 PASS/BLOCK/SKIP/WARN，终端只在异常态写出该词；
#             通过态由单列宽勾号承载，避免连续数十步的重复大写词淹没真正的异常
# ------------------------------------------------------------------------------
# 用法示例:
#   GATE_SUPPRESS=0
#   . "$ROOT_DIR/scripts/sh/lib/gate-runtime.sh"
#   gate_init pre-commit
#   write_step_banner "STAGED-HYGIENE-01"
#   write_step_verdict "STAGED-HYGIENE-01" PASS "暂存区物理卫生合规"
# ==============================================================================

# 本库被点源加载，不在子 shell 中执行；此处重新声明完整防御选项。
# 点源它的四个 Runner 本身已是 set -euo pipefail，故这是幂等加固而非改变调用方语义。
set -euo pipefail

# 步骤登记表投影缓存：单次进程内只投影一次，避免每步都拉起 node。
GATE_STEP_TSV=""
GATE_STEP_TOTAL=0
GATE_SUPPRESS="${GATE_SUPPRESS:-0}"
GATE_ENTRY_ID="${GATE_ENTRY_ID:-}"
GATE_ROOT_DIR="${GATE_ROOT_DIR:-}"
GATE_NODE_BIN="${GATE_NODE_BIN:-node}"
GATE_START_TIME="$(date +%s 2>/dev/null || echo 0)"
GATE_STEP_RESULTS=""

# 隔离 Git 全局/系统配置：POSIX 下使用 /dev/null，仅在 Windows Git Bash/MSYS/Cygwin 下使用 NUL，
# 防止在 Linux 仓库根目录下误建字面量为 NUL 的实体文件。
gate_init_git_isolation() {
    local root_fallback="${1:-${GATE_ROOT_DIR:-$(pwd)}}"
    local null_dev="/dev/null"
    case "$(uname -s 2>/dev/null || echo '')" in
        MINGW*|MSYS*|CYGWIN*) null_dev="NUL" ;;
    esac
    export GIT_CONFIG_GLOBAL="${GIT_CONFIG_GLOBAL:-$null_dev}"
    export GIT_CONFIG_SYSTEM="${GIT_CONFIG_SYSTEM:-$null_dev}"
    export GIT_CONFIG_NOSYSTEM="${GIT_CONFIG_NOSYSTEM:-1}"
    export XDG_CONFIG_HOME="${XDG_CONFIG_HOME:-$root_fallback}"
}

# 统一探测运行时工具链（Node/Npm/Python/Cargo），并同步更新 GATE_NODE_BIN。
gate_resolve_runtime_bins() {
    NODE_BIN=$(command -v node 2>/dev/null || command -v node.exe 2>/dev/null || echo "")
    NPM_BIN=$(command -v npm 2>/dev/null || command -v npm.cmd 2>/dev/null || echo "")
    PYTHON_BIN=$(command -v python3.12 2>/dev/null || command -v python3 2>/dev/null || command -v python 2>/dev/null || command -v py 2>/dev/null || echo "python3")
    CARGO_BIN=$(command -v cargo 2>/dev/null || command -v cargo.exe 2>/dev/null || echo "")
    if [[ -z "$CARGO_BIN" && -n "$NODE_BIN" && -n "${GATE_ROOT_DIR:-}" && -f "${GATE_ROOT_DIR}/scripts/common/resolve-cargo.js" ]]; then
        CARGO_BIN=$("$NODE_BIN" "${GATE_ROOT_DIR}/scripts/common/resolve-cargo.js" --print 2>/dev/null || echo "")
    fi
    if [[ -n "$NODE_BIN" ]]; then
        GATE_NODE_BIN="$NODE_BIN"
    fi
}

# 抑制模式承诺在标准输出给出单一机器可读文档，
# 任何人类可读行都会破坏该文档，故宿主输出统一受此开关抑制。
gate_log() {
    if [[ "${GATE_SUPPRESS}" -eq 0 ]]; then
        printf '%s\n' "$*"
    fi
}

gate_log_err() {
    if [[ "${GATE_SUPPRESS}" -eq 0 ]]; then
        printf '%s\n' "$*" >&2
    fi
}

# 纯 POSIX awk 从单源步骤登记表 JSON 投影指定条目 TSV（无 Node 运行时下的只读兜底）。
gate_project_registry_posix_awk() {
    local registry_json="$1"
    local entry_id="$2"
    awk -v target_entry="${entry_id}" '
        function unescape(s) {
            gsub(/\\\\/, "\\", s)
            gsub(/\\"/, "\"", s)
            return s
        }
        function extract_field(line, key,    val) {
            if (match(line, "\"" key "\"[[:space:]]*:[[:space:]]*\"([^\"]|\\\\\")*\"")) {
                val = substr(line, RSTART, RLENGTH)
                sub("^\"" key "\"[[:space:]]*:[[:space:]]*\"", "", val)
                sub("\"$", "", val)
                return unescape(val)
            }
            return ""
        }
        function extract_int(line, key,    val) {
            if (match(line, "\"" key "\"[[:space:]]*:[[:space:]]*[0-9]+")) {
                val = substr(line, RSTART, RLENGTH)
                sub("^\"" key "\"[[:space:]]*:[[:space:]]*", "", val)
                return val
            }
            return ""
        }
        function flush_step() {
            if (in_step && step_id != "") {
                ord++
                printf "%d\t%s\t%s\t%s\t%s\n", ord, step_id, step_rule, step_title, step_timeout
            }
            in_step = 0; step_id = ""; step_rule = ""; step_title = ""; step_timeout = ""
        }
        BEGIN { in_entries = 0; in_target = 0; entry_depth = 0; in_steps = 0; in_step = 0; ord = 0 }
        {
            line = $0
            gsub(/\r/, "", line)
            if (!in_entries) {
                if (line ~ /"entries"[[:space:]]*:/) in_entries = 1
                next
            }
            if (!in_target) {
                if (line ~ "\"" target_entry "\"[[:space:]]*:[[:space:]]*\\{") {
                    in_target = 1
                    entry_depth = 1
                }
                next
            }
            if (!in_steps) {
                if (line ~ /"steps"[[:space:]]*:[[:space:]]*\[/) {
                    in_steps = 1
                } else {
                    if (line ~ /\{/) entry_depth++
                    if (line ~ /\}/) {
                        entry_depth--
                        if (entry_depth <= 0) in_target = 0
                    }
                }
                next
            }
            if (line ~ /^[[:space:]]*\]/) {
                flush_step()
                exit 0
            }
            if (line ~ /\{/) {
                in_step = 1
                step_id = ""; step_rule = ""; step_title = ""; step_timeout = ""
                next
            }
            if (in_step) {
                if (line ~ /^[[:space:]]*\}/) {
                    flush_step()
                    next
                }
                v = extract_field(line, "id"); if (v != "") step_id = v
                v = extract_field(line, "ruleId"); if (v != "") step_rule = v
                v = extract_field(line, "title"); if (v != "") step_title = v
                v = extract_int(line, "timeoutSeconds"); if (v != "") step_timeout = v
            }
        }
    ' "${registry_json}"
}

# 加载步骤登记表投影；有 Node 时优先使用校验投影器，无 Node 时直接从 SSOT JSON 解析，绝不回落合成标识。
gate_init() {
    GATE_ENTRY_ID="${1:-${GATE_ENTRY_ID}}"
    if [[ -z "${GATE_ENTRY_ID}" ]]; then
        echo "✖ BLOCK  门禁运行时缺少条目标识 (gate_init <entryId>)" >&2
        return 1
    fi
    if [[ -n "${GATE_STEP_TSV}" ]]; then
        return 0
    fi
    local registry_js="${GATE_ROOT_DIR}/scripts/common/gate-step-registry.js"
    local registry_json="${GATE_ROOT_DIR}/scripts/common/gate-step-registry.json"
    if command -v "${GATE_NODE_BIN}" >/dev/null 2>&1 && [[ -f "${registry_js}" ]]; then
        GATE_STEP_TSV=$("${GATE_NODE_BIN}" "${registry_js}" --entry "${GATE_ENTRY_ID}" --tsv 2>/dev/null) || {
            echo "✖ BLOCK  单源步骤登记表无法投影 ${GATE_ENTRY_ID} 条目" >&2
            return 1
        }
    elif [[ -f "${registry_json}" ]]; then
        GATE_STEP_TSV=$(gate_project_registry_posix_awk "${registry_json}" "${GATE_ENTRY_ID}") || true
        if [[ -z "${GATE_STEP_TSV}" ]]; then
            echo "✖ BLOCK  单源步骤登记表 JSON 无法投影 ${GATE_ENTRY_ID} 条目" >&2
            return 1
        fi
    else
        echo "✖ BLOCK  单源步骤登记表缺失: ${registry_json}" >&2
        return 1
    fi
    GATE_STEP_TOTAL=$(grep -c . <<< "${GATE_STEP_TSV}" || true)
    GATE_STEP_TOTAL="${GATE_STEP_TOTAL:-0}"
    return 0
}

# 输出 "序号<TAB>步骤标识<TAB>规则标识<TAB>标题<TAB>超时秒数"；未登记标识返回非零。
get_step_meta() {
    local step_id="$1"
    gate_init || return 1
    local row
    row=$(awk -F'\t' -v id="${step_id}" '$2 == id { print; exit }' <<< "${GATE_STEP_TSV}")
    if [[ -z "${row}" ]]; then
        echo "✖ BLOCK  未登记的步骤标识 '${step_id}'，请在 scripts/common/gate-step-registry.json 声明" >&2
        return 1
    fi
    printf '%s' "${row}"
}

get_step_timeout() {
    local step_id="$1"
    local default_sec="${2:-60}"
    local row raw_timeout
    row=$(get_step_meta "${step_id}") || return 1
    raw_timeout=$(printf '%s\n' "${row}" | cut -f5)
    if [[ "${raw_timeout}" =~ ^[0-9]+$ ]] && (( 10#${raw_timeout} > 0 )); then
        printf '%s\n' "${raw_timeout}"
    else
        printf '%s\n' "${default_sec}"
    fi
}

write_step_banner() {
    local step_id="$1"
    local row ordinal title
    row=$(get_step_meta "${step_id}") || return 1
    ordinal=$(cut -f1 <<< "${row}")
    title=$(cut -f4 <<< "${row}")
    gate_log "▶ [${ordinal}/${GATE_STEP_TOTAL}] ${step_id}  ${title}"
}

# 状态词表为四态闭包；越界状态直接阻断，而非静默渲染为未定义标记。
write_step_verdict() {
    local step_id="$1"
    local status="$2"
    local detail="${3:-}"
    local glyph
    # 四态投影（一体两面）：协议层状态词恒为 PASS/BLOCK/SKIP/WARN，调用点入参不得改写；
    # 呈现层只在 PASS 时隐去大写词，因为绿色勾号已完整表达「通过」。
    # 异常态保留大写词：读者扫视时必须一眼分辨出哪一步没有通过。
    local label=""
    case "${status}" in
        PASS) glyph="✔" ; label="" ;;
        BLOCK) glyph="✖" ; label=" BLOCK " ;;
        SKIP) glyph="↷" ; label=" SKIP  " ;;
        WARN) glyph="▲" ; label=" WARN  " ;;
        *)
            echo "✖ BLOCK  write_step_verdict 收到四态闭包外状态 '${status}' (步骤 ${step_id})" >&2
            return 1
            ;;
    esac
    get_step_meta "${step_id}" >/dev/null || return 1
    if [[ -n "${GATE_STEP_RESULTS}" ]]; then
        GATE_STEP_RESULTS="${GATE_STEP_RESULTS},${step_id}:${status}"
    else
        GATE_STEP_RESULTS="${step_id}:${status}"
    fi
    if [[ -n "${detail}" ]]; then
        gate_log "  ${glyph}${label} ${step_id}  ${detail}"
    else
        gate_log "  ${glyph}${label} ${step_id}"
    fi
}

complete_gate_telemetry() {
    local status="${1:-PASS}"
    local files_count="${2:-0}"
    local raw_log="${3:-}"
    local gate="${4:-${GATE_ENTRY_ID:-pre-commit}}"
    local logger_js="${GATE_ROOT_DIR}/scripts/common/gate-telemetry-logger.js"
    if [[ ! -f "${logger_js}" ]]; then
        return 0
    fi

    local now elapsed_ms=0
    now=$(date +%s 2>/dev/null || echo 0)
    if [[ -n "${GATE_START_TIME:-}" && "${GATE_START_TIME}" -gt 0 ]]; then
        elapsed_ms=$(( (now - GATE_START_TIME) * 1000 ))
        [[ "$elapsed_ms" -lt 0 ]] && elapsed_ms=0
    fi

    local tmp_payload
    tmp_payload=$(mktemp 2>/dev/null || echo "/tmp/gate-telemetry-$$.json")
    "${GATE_NODE_BIN}" -e '
const fs = require("fs");
const gate = process.argv[1];
const status = process.argv[2];
const elapsed = Number(process.argv[3]) || 0;
const filesCount = Number(process.argv[4]) || 0;
const outcomesStr = process.argv[5] || "";
const rawLog = process.argv[6] || "";
const dest = process.argv[7];

const passed = [];
const failed = [];
const skipped = [];
const items = outcomesStr.split(",").filter(Boolean);
for (const item of items) {
  const parts = item.split(":");
  const id = parts[0];
  const s = parts[1];
  if (s === "PASS") passed.push(id);
  else if (s === "BLOCK") failed.push(id);
  else if (s === "SKIP") skipped.push(id);
}

const payload = {
  gate,
  status,
  durationMs: elapsed,
  filesCount,
  stepsSummary: {
    total: items.length,
    passed,
    failed,
    skipped
  },
  failures: [],
  rawLogOutput: rawLog
};
fs.writeFileSync(dest, JSON.stringify(payload));
' "$gate" "$status" "$elapsed_ms" "$files_count" "${GATE_STEP_RESULTS}" "$raw_log" "$tmp_payload" 2>/dev/null || true

    "${GATE_NODE_BIN}" "${logger_js}" --record-file "$tmp_payload" >/dev/null 2>&1 || true
    rm -f "$tmp_payload" 2>/dev/null || true
    return 0
}

# 等待后台进程结束，超时则级联终止并落盘诊断快照。
# 返回 0 表示进程在阈值内自行退出；返回 124 表示看门狗已介入。
wait_with_timeout() {
    local pid="$1"
    local timeout_sec="$2"
    local name="$3"
    local log_file="${4:-}"
    local prefix="${5:-timeout}"
    local count=0
    while kill -0 "${pid}" 2>/dev/null; do
        if [[ "${count}" -ge "${timeout_sec}" ]]; then
            gate_log_err "⚠️ ${name} 执行超时 (${timeout_sec}s，PID: ${pid})，强制终止进程..."
            kill -TERM "${pid}" 2>/dev/null || true
            sleep 1
            kill -KILL "${pid}" 2>/dev/null || true

            local diag_dir="${GATE_ROOT_DIR}/.audit-logs"
            mkdir -p "${diag_dir}" 2>/dev/null || true
            local timestamp
            timestamp=$(date +"%Y%m%d-%H%M%S" 2>/dev/null || echo "unknown")
            local safe_name
            safe_name=$(printf '%s' "${name}" | tr ' ' '_' | tr '[:upper:]' '[:lower:]')
            local diag_file="${diag_dir}/${prefix}-${safe_name}-${timestamp}.log"
            {
                echo "================================================================================"
                echo "⚠️ WATCHDOG TIMEOUT 诊断快照"
                echo "================================================================================"
                echo "目标模块: ${name}"
                echo "进程 PID: ${pid}"
                echo "超时阈值: ${timeout_sec} 秒"
                echo "触发时间: $(date -u +"%Y-%m-%dT%H:%M:%SZ" 2>/dev/null || date)"
                echo "处置措施: 看门狗已触发 SIGTERM/SIGKILL 级联终止进程"
                echo "--------------------------------------------------------------------------------"
                echo "【最后捕获的标准输出与错误日志】:"
                if [[ -n "${log_file}" && -f "${log_file}" ]]; then
                    tail -n 100 "${log_file}"
                else
                    echo "(日志内容为空或未指定日志文件)"
                fi
                echo "================================================================================"
            } > "${diag_file}" 2>/dev/null || true
            gate_log_err "💡 超时诊断快照已落盘至: ${diag_file}"
            "${GATE_NODE_BIN}" "${GATE_ROOT_DIR}/scripts/common/log-rotator.js" --prune >/dev/null 2>&1 || true
            return 124
        fi
        sleep 1
        count=$((count + 1))
    done
    wait "${pid}" 2>/dev/null || return $?
    return 0
}

gate_write_failure_envelope() {
    "${GATE_NODE_BIN}" "${GATE_ROOT_DIR}/scripts/common/gate-failure-contract.js" --write-envelope "$@"
}
