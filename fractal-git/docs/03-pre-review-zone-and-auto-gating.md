# 03. 提交预审门禁、静态检查器与检疫隔离规约

> **所属模块**：`fractal-git/docs/`
> **核心议题**：客观说明 Taxis 内核门禁（`fg-gate`）、检疫隔离（`.taxis/quarantine/`）与独立遥测链（`refs/fractal/telemetry/*`）的**实际实现能力与明确边界**，区分静态启发式检查、需外部执行器的实测指标以及权威晋级回执契约。

---

## 1. 架构动机：为何在版本控制内核中内嵌门禁与证据契约

传统 Git 的 `add` / `commit` 流程不对变更内容或测试证据做语义约束。在多智能体协作中，模型容易产出语法截断、循环内重复堆分配、恒真断言（`assert!(true)`）或越权修改受保护分支的变更。

Taxis 在内核中拆分了三类职责，而非混为一谈：
1. **零 TOCTOU 本地提交与合并守卫**（`taxis commit` / `taxis merge` / `taxis daemon`）：执行提交信息契约检查、动态 `verify_human_authority` 分支/主干权限守卫与纯 Rust 内置 `pipeline_hooks.rs` 检查（外部 `.git/hooks/*` shell 桥接已移除）。`commit` 通过 `collect_staged_hook_blobs` 提取 `HookContext::staged_blobs` 内存快照，使 `HygieneConflictHook` 与 `AutoAuditHook` 直接审查索引区已写入的对象内容而非易变磁盘文件；`merge.rs` 在严格策略下对干净合入增量对象执行同等扫描，`daemon_runtime.rs` 则对齐 `strict_vault` 判定并执行行内密钥与污点检查。
2. **静态检查与候选诊断**（`fg-gate`）：TKCV 词法/结构启发式检查器（`verifier/mod.rs` + `verifier/lexical.rs`）、可选 `audit_engine` 多语言 AST/安全扫描器与 IKCE 静态变异候选/恒真断言检测。
3. **可信实测、Ring 1 回流与主干晋级门控**（`taxis audit ingest` + `taxis promotion` + [`quality-evidence.md`](quality-evidence.md)）：外部测试/变异执行器或 Ring 1 `auto-refactor` Praxis 产出的实证数据封装为 RFC 8785 规范 JSON，经 `taxis audit ingest` 验证提交 `tree_oid` 并以 SM3 / HMAC-SM3 封印写入 `refs/fractal/audit/...`；缺失实测证据时必须显式标记 `unmeasured` 并闭环拒绝晋级。

```mermaid
flowchart TD
  DIRTY["Agent 编码产出"] --> COMMIT["taxis commit / verify"]
  COMMIT --> STATIC["静态检查层 (fg-gate)<br/>• 提交信息与分支守卫<br/>• TKCV 词法/结构启发式检查<br/>• 可选 audit_engine AST 规则<br/>• IKCE 恒真断言诊断 + 变异候选"]
  STATIC -->|"静态阻断违规"| REJECT["拒绝提交 / 返回结构化诊断"]
  STATIC -->|"静态通过"| EVIDENCE{"是否具备外部执行器<br/>产出的已签名 v1 回执?"}
  EVIDENCE -->|"仅本地沙箱开发分支"| SANDBOX["写入 .taxis/objects/ 与 repo.txc<br/>(质量数值保留 unmeasured/null)"]
  EVIDENCE -->|"触发防作伪/信用阻断"| QUARANTINE["隔离至 .taxis/quarantine/<br/>保留补丁供人工/上级复核"]
  EVIDENCE -->|"已签名回执 + HMAC-SM3 鉴权通过"| PROMOTE["允许推进受保护主干<br/>(taxis promotion approve)"]
```

---

## 2. TKCV（`KernelAstVerifier`）：静态词法与结构启发式检查

> **事实澄清**：尽管历史文档曾将 TKCV 类比为 Linux eBPF Verifier 或“形式化证明”，实际实现（[`../crates/fg-gate/src/verifier/mod.rs`](../crates/fg-gate/src/verifier/mod.rs)）是一个**确定性的纯内存词法与结构启发式扫描器**，**并非**形式化定理证明器、SMT 求解器或符号执行引擎。

### 2.1 当前实现的静态检查与内核审计引擎

[`verifier/mod.rs`](../crates/fg-gate/src/verifier/mod.rs) 与 [`verifier/lexical.rs`](../crates/fg-gate/src/verifier/lexical.rs) 执行快速词法与结构检查：

| 检查项 | 关联规则 | 实际检测方式 | 默认级别 |
| :--- | :--- | :--- | :---: |
| **路径越界防护** | `GUARD-JAIL-001` | 校验路径是否包含 `..`、绝对路径或盘符，并核对允许的 Path Jail 前缀列表 | `Block` |
| **循环内瞬态堆分配模式** | `FGT-PRF-001` | 通过跳过字符串与行尾注释的 `LoopBraceState` 追踪 `for`/`while`/`loop`/`.for_each(` 作用域，阻断瞬态堆分配模式（保留 `=> fail_fatal` / `fail_usage` / `reject` 冷错误处理豁免与 `CfgTestBlockState` 测试块豁免） | `Block` |
| **句柄成对释放提示** | `FGT-VRF-001` | 启发式检查打开句柄与释放/作用域闭合配对 | `Warn` |
| **函数形参数量收敛** | `FGT-VRF-001` | 聚合跨行 Rust 函数签名并跳过 `extern` ABI 与 `#[cfg(test)]` 块，单行非 `self` 形参超 `max_parameters`（默认 `3`）触发 `Block`，多行签名触发 `Warn` | `Block` / `Warn` |
| **破坏性递归删除防护** | `GUARD-DESTR-001` | 拦截向 `remove_dir_all` 等删除原语传入根路径或未约束动态变量的危险模式 | `Block` |

更深度的多语言语法树与安全规则审查由独立模块 [`../crates/fg-gate/src/audit_engine/`](../crates/fg-gate/src/audit_engine/) 承担（受 Cargo 特性 `ast-gate` 控制），包含四类内核审计组件：
1. **JS/TS AST 专家（`oxc_ts_experts/`）**：经 `oxc_parser` 覆盖 `.ts/.tsx/.mts/.cts` 及 `.js/.jsx/.mjs/.cjs`（`SourceType::unambiguous()` 解析 `.js`），检测成员 `*.execSync` 注入（`SEC-VUL-002`）与 `ExportNamed`/`ExportAll` 重导出循环引用（`cycles.rs` Tarjan SCC）。
2. **Rust `syn` AST 专家（`rust_expert.rs`、`rust_visitor.rs`、`rust_visit_impl.rs`）**：通过 `syn::visit::Visit` 深入自由函数、`impl` 方法（`visit_impl_item_fn`）与 `trait` 默认方法（`visit_trait_item_fn`），借助 `proc-macro2` 行号位置做逐块 `// SAFETY:` 邻近校验（`has_safety_comment_near`），并在非测试 `.rs` 文件 `syn::parse_file` 失败时闭环报 `FGT-VRF-001` Error。
3. **两阶段密钥扫描（`hygiene_expert/{secrets.rs,secrets_rules.rs}`）**：基于完整 `dict_link` 后缀链的 $O(N)$ `AcMatcher` 预筛 16 类令牌前缀 + 上下文感知香农熵检测（阈值 `>= 4.2`、长度 `>= 20`），叠加 UUID / Hex SHA / URL / 占位符与 `taxis:allow-secret` / `gitleaks:allow` 降噪过滤，统一报告 `HC-SECRET`。
4. **有界 Shell 污点传播（`polyglot_experts/{shell_taint.rs,shell_taint_operands.rs}`）**：采用循环零堆分配、跳数上界 `TAINT_VISIT_LIMIT = 64` 的词法来源追踪，识别动态未受控递归删除（`GUARD-DESTR-001`）与 PowerShell 只读变量遮蔽（`GUARD-VAR-001`），并对 `.rs` 内联 `#[cfg(test)]` 块做作用域豁免。

---

## 3. IKCE（`KernelCanaryEngine`）：静态诊断与实测变异的严格分界

在 [`../crates/fg-gate/src/canary/mod.rs`](../crates/fg-gate/src/canary/mod.rs) 中，静态诊断与实测结果被明确分离：

1. **静态能力（不运行代码或测试）**：
   - 基于文本生成四类候选诊断：`OperatorInversion`（如 `>` → `<=`）、`BooleanFlip`（`true` ↔ `false`）、`BoundaryShift`（`+ 1` ↔ `- 1`）以及 `TautologicalAssert`（检测 `assert!(true)`、`assert_eq!(1, 1)`、`assert_eq!(x, x)` 等恒真断言）。
   - 仅生成候选列表**不等于**测试已运行，也不会产生击杀率。
2. **实测能力（需注入外部 `MutationRunner` 执行适配器）**：
   - 只有配置了真实执行适配器、确认基线测试通过并逐样本绑定执行结果后，才以**实际执行的变异体数量**为分母计算击杀率：
     $$K = \frac{D_{\text{killed}}}{D_{\text{executed}}} \times 100\%$$
   - 默认阈值 `min_kill_rate = 0.60`（60%）。
3. **诚实缺失语义（Fail-Closed）**：
   - 当缺少外部执行证据时，返回 `unmeasured`；策略要求实测证据时返回 `ReviewUnavailable`；`taxis verify` 在无执行器时将对应质量数值置为 `null`，不能满足需要实测证据的主干晋级要求。

---

## 4. 贝叶斯信用评估与物理检疫隔离（`.taxis/quarantine/`）

### 4.1 Jeffreys $\text{Beta}(0.5, 0.5)$ 共轭后验（`crates/fg-gate/src/credit.rs`）
- 给定实测通过次数 $s$ 与总试验次数 $n$：
  $$\hat{\mu} = \frac{0.5 + s}{1.0 + n}$$
- **零试验诚实语义**：当 $n = 0$ 时，$\hat{\mu} = 0.5$ 仅反映无信息先验，不代表任何实测信誉；默认最低信用阈值为 `0.65`。
- 信用模块是客观统计评估与阈值/防作伪判定工具，**不存在**“高信用自动跳过所有检查”的硬编码后门。

### 4.2 检疫隔离机制
当检测到恒真断言规避、信用低于阈值或显式 `BLOCK_GAMING_DETECTED` 时，内核不会静默丢弃改动，而是将未批准变更保存至 `.taxis/quarantine/`，供 `taxis quarantine list|show|restore|discard` 审计、恢复或销毁。

---

## 5. 遥测审计链与权威回执的区分

Taxis 存在两套定位不同的记录机制，文档与调用方必须严格区分：

| 机制 | 算法与载体 | 定位与安全边界 |
| :--- | :--- | :--- |
| **紧凑遥测链 (`refs/fractal/telemetry/*`)** | HMAC-SHA1，单行 `< 350B` NDJSON，`crates/fg-topology/src/refs.rs` | 历史诊断与演化轨迹记录。受 `verify_telemetry_update_policy` 限制禁止强制覆写或删除；落盘时由 `apply_os_telemetry_protection` 施加 Windows 只读属性或 Unix `0o444` + **尽力而为（best-effort）`chattr +a`**（无特权或文件系统不支持时静默跳过，属于防误写加固而非防提权安全边界）。**缺少试验样本分母，不能作为权威晋级依据。** |
| **质量证据 v1 回执 (`.taxis/verify-receipt.json`)** | RFC 8785 规范 JSON + **SM3 / HMAC-SM3**，32 字节显式 `AuthoritySecret`（无默认生产密钥） | 权威结构化审查与晋级凭证。见 [`quality-evidence.md`](quality-evidence.md)。 |
