# 09. 隔离工作区、内核静态检查与遥测审计规约

> **所属模块**：`fractal-git/docs/`
> **核心议题**：客观说明 Taxis 的受限工作树隔离、静态检查器（TKCV）、静态变异诊断与实测适配器契约（IKCE）、贝叶斯信用与检疫区（`.taxis/quarantine/`），以及紧凑遥测审计链（`refs/fractal/telemetry/*`）与 v1 权威质量回执（`quality-evidence.md`）的边界划分。
> **关联 Crate**：`fg-core`, `fg-pools`, `fg-topology`, `fg-gate`, `fg-storage`, `fg-native`
> **SSOT 契约**：`FGT-COR-001`, `FGT-STO-001`, `FGT-GAT-001`, `FGT-TOP-001`, `FGT-LCK-001`, `FGT-PRF-001`, `FGT-VRF-001`, `FGT-POL-001`, `FGT-TRN-001`

---

## 一、 架构动机与职责边界

多智能体并发开发场景需要同时处理三类容易混淆的问题：
1. **工作树范围隔离**：避免多个并发任务相互覆盖文件或污染受保护主干；
2. **静态规则检查 vs. 实测验证证据**：明确区分毫秒级静态诊断（不执行代码/测试）与真实测试/变异执行结果，杜绝将静态扫描结果伪装为实测覆盖率或变异击杀率；
3. **诊断历史轨迹 vs. 权威晋级凭证**：将轻量级历史演化遥测（HMAC-SHA1 紧凑 NDJSON）与结构化可信审查回执（RFC 8785 + SM3/HMAC-SM3，见 [`quality-evidence.md`](quality-evidence.md)）严格分层。

---

## 二、 受限工作树隔离与路径安全守卫 (`FGT-POL-001`)

> **事实澄清**：历史架构草案中的 `WorktreePool`、`SandboxPool` 与 `DirectBypassPool` 均已从 `fg-pools` 移除（`fg-pools` 当前包含线程局部字节缓冲池 `PageBufferPool`、字节预算 LRU 缓存 `ByteLruCache`、单环 SIEVE 缓存 `SieveRingCache` 与 16 分片抗扫描缓存 `ShardedSieveCache`，详见 [`17-dag-revset-sieve-cache-and-distribution-guide.md`](17-dag-revset-sieve-cache-and-distribution-guide.md)）。

当前工作树分配与生命周期管理由 [`worktree.rs`](../src/bin/taxis_cmd/worktree.rs)、[`worktree_lifecycle.rs`](../src/bin/taxis_cmd/worktree_lifecycle.rs) 与 `fg-native` `WKTR` 节实现：
- **分配、隔离与登记**：通过 `taxis worktree add <rel-path> --mode <virtual|cow|sparse> --scope <prefix>` 创建并登记至 `.taxis/repo.txc` 的 `WKTR` 节，同时在 `<common_dir>/projections/<wt_id>/` 下为其分配独立的 `HEAD`、`index.txi`、`workflow.txw` 与按需 `cache/worktree.txw`（隔离 `merge`/`cherry-pick`/`revert`/`rebase`/`stash` 与热侧车状态），并受 `QuotaGovernor` 并发配额与 `DiskBlackboardStore` 黑板路径租约冲突检查约束；
- **锁定与只读安全回收**：`taxis worktree lock [--reason ...]` / `unlock` 在 `WKTR` v2 扩展负载持久化锁标记，阻止误删或被 `prune` 清理；`taxis worktree remove [-f]` 借助 `remove_tree_clearing_readonly` 在不跟随符号链接或 NTFS Junction 的前提下清除只读属性并清理工作树目录及 `projections/<wt_id>/`，失效目录可通过 `taxis worktree prune` 回收 `WKTR` 记录（实际耗时取决于文件系统与目录文件规模，不承诺固定 `<20ms` 硬上限）；
- **路径越界阻断**：目标路径与范围前缀均经 `fg_core::validate_repo_relative_path` 与 `fg_core::safe_join` 校验，拒绝 `..`、绝对路径及 Windows 盘符。

---

## 三、 内核静态检查器 (TKCV) 与变异诊断引擎 (IKCE)

### 3.1 TKCV：纯内存静态词法与结构启发式检查
[`../crates/fg-gate/src/verifier/mod.rs`](../crates/fg-gate/src/verifier/mod.rs) 与 [`../crates/fg-gate/src/verifier/lexical.rs`](../crates/fg-gate/src/verifier/lexical.rs) 共同实现**纯内存词法与结构启发式检查器**（并非形式化定理证明器或 Linux eBPF 抽象解释器），当前覆盖 5 类检查项：

| 检查项 | 关联规则 | 实际检测内容 | 默认级别 |
| :--- | :--- | :--- | :---: |
| **空间拓扑边界** | `GUARD-JAIL-001` | 阻断 `..` 相对路径逃逸与绝对路径/盘符；校验 Path Jail 前缀约束 | `Block` |
| **循环瞬态堆分配模式** | `FGT-PRF-001` | 借助字符串/注释感知的 `LoopBraceState` 追踪 `for`/`while`/`loop`/`.for_each(` 体，拦截瞬态堆分配（豁免 `#[cfg(test)]` 块与 `=> fail_fatal`/`fail_usage`/`reject` 冷分支） | `Block` |
| **句柄生命周期提示** | `FGT-VRF-001` | 启发式提示句柄释放与作用域闭合 | `Warn` |
| **函数形参收敛** | `FGT-VRF-001` | 支持跨行 Rust 签名拼接并跳过 `extern` ABI 与 `#[cfg(test)]`，非 `self` 形参 > `3` 时单行触发 `Block`、多行触发 `Warn` | `Block` / `Warn` |
| **反破坏性删除** | `GUARD-DESTR-001` | 静态阻断 `fs::remove_dir_all` 等原语的根路径或未约束动态路径 | `Block` |

此外，[`crates/fg-gate/src/audit_engine/`](../crates/fg-gate/src/audit_engine/)（受 Cargo 特性 `ast-gate` 控制）已硬化为完整静态分析套件：
- **Oxc JS/TS 解析**（`oxc_ts_experts/`）：覆盖 `.ts/.tsx/.mts/.cts` 及 `.js/.jsx/.mjs/.cjs`（`SourceType::unambiguous()`），识别 `*.execSync` 危险调用（`SEC-VUL-002`）与 `ExportNamed`/`ExportAll` 导入循环（Tarjan SCC）；
- **Rust `syn` AST**（`rust_expert.rs` / `rust_visitor.rs` / `rust_visit_impl.rs`）：遍历自由函数、`visit_impl_item_fn` 与 `visit_trait_item_fn`，校验逐块邻近 `// SAFETY:`（`has_safety_comment_near`），非测试 `.rs` 解析失败报 `FGT-VRF-001` Error；
- **密钥与 Shell 污点**：两阶段 `AcMatcher` + 香农熵（`>= 4.2`）密钥扫描（`secrets.rs` / `secrets_rules.rs`，报 `HC-SECRET`）及循环零分配、上限 `TAINT_VISIT_LIMIT = 64` 的有界 Shell 污点传播与 PowerShell 只读变量遮蔽检查（`shell_taint.rs` / `shell_taint_operands.rs`，`GUARD-DESTR-001` / `GUARD-VAR-001`）。

### 3.2 IKCE、外部实测隔离执行与 Ring 1 证据接入
[`../crates/fg-gate/src/canary/mod.rs`](../crates/fg-gate/src/canary/mod.rs) 提议算子翻转、布尔取反和边界偏移等文本变异候选，并独立诊断 `assert!(true)`、`assert_eq!(1, 1)`、`assert_eq!(x, x)` 等恒真断言。候选数反映可供执行的样本数，只有带样本身份的执行结果可以形成击杀率。

配置了外部 `MutationRunner` 执行适配器时，适配器负责确认基线通过并将样本身份绑定到完成的变异试验。击杀率以实际执行的变异数为分母，现有默认阈值为 60%。缺少执行证据时返回 `unmeasured`，要求执行证据的策略返回 `ReviewUnavailable`。`taxis verify` 生成的静态回执保留门禁结论，质量数值为 `null`，用于提交晋升申请时返回缺少实测证据；若传入 `--exec` 运行外部测试命令，[`verify_exec_job.rs`](../src/bin/taxis_cmd/verify_exec_job.rs) 会将其绑定至 Win32 Job Object（`KILL_ON_JOB_CLOSE`）或 Unix 独立进程组（`pgid`），确保超时或守卫析构时整棵子孙进程树被终止。

此外，Ring 1 分析器（如 `auto-refactor` Praxis）产出的完整 schema-v1 `AnalysisEvidence` 可通过 `taxis audit ingest --evidence <path>` 校验提交 `tree_oid` 并经 `bootstrap_scheduler_telemetry` 延续 `previousEvidenceDigest` 摘要链后签发 HMAC-SM3 权威回执至 `refs/fractal/audit/...`。

### 3.3 贝叶斯信用评估与检疫隔离区 (`.taxis/quarantine/`)
[`../crates/fg-gate/src/credit.rs`](../crates/fg-gate/src/credit.rs) 采用 Jeffreys $\text{Beta}(0.5, 0.5)$ 共轭后验计算统计信用：

$$\hat{\mu} = \frac{\alpha_0 + s}{\alpha_0 + \beta_0 + n}, \quad \alpha_0 = 0.5, \;\beta_0 = 0.5$$

- **诚实先验边界**：零个实测试验（$n = 0$）时，均值（`0.5`）和区间只描述先验，不代表实测信誉；
- **检疫与现场保留**：触发防作伪违规（`BLOCK_GAMING_DETECTED`）或信用低于阈值（默认 `0.65`）时，拒绝合入主分支并将未批准改动保存为补丁至 `.taxis/quarantine/`，供 `taxis quarantine` 审计、恢复或清理。

---

## 四、 紧凑遥测审计链 (`refs/fractal/telemetry/*`) 及其安全边界

### 4.1 五层分支与独立遥测命名空间
```text
refs/fractal/
├── trunk                                               # Tier 1: 全局集成主干
├── cell/{cell_id}/main                                 # Tier 2: 部门集成主线
├── cell/{cell_id}/card/{card_id}/main                  # Tier 3: 规范任务卡分支（拒绝 4 段旧格式）
├── cell/{cell_id}/card/{card_id}/sub/{subagent_id}     # Tier 4: SubAgent 探索叶分支
└── telemetry/                                          # 独立遥测审计命名空间（与业务代码分支分离）
    ├── cell/{cell_id}/ledger                           # 紧凑遥测哈希链 (单行 NDJSON < 350B)
    ├── card/{card_id}/summary                          # 线性归约里程碑快照
    └── commit/{commit_oid}                             # 单次提交诊断记录
```

- **单调只增策略**：`crates/fg-topology/src/refs.rs` 中的 `verify_telemetry_update_policy` 阻断遥测引用的强制覆写与删除；
- **签名算法与权威边界**：
  - 紧凑遥测记录（`AuditRecord`）使用 **HMAC-SHA1** 串联前序哈希指纹与 Lamport 逻辑时钟（`< 350B` 单行 NDJSON），并支持 `merge_cat_sort_uniq` 按 `(clk, actor, rev)` 合并。
  - **关键声明**（与 [`quality-evidence.md`](quality-evidence.md) 一致）：紧凑遥测记录缺少试验样本身份与分母，仅作为历史诊断/演化轨迹，**不能替代或升级为权威晋级回执**；权威晋级必须使用 RFC 8785 + **SM3 / HMAC-SM3** 签名的 v1 回执与显式 32 字节 `AuthoritySecret`（无默认生产密钥）。
- **操作系统级保护的真实边界（`refs_protection.rs`）**：
  - `apply_os_telemetry_protection` 在 Windows 上设置文件只读属性（`set_readonly(true)`），在 Unix/Linux 上设置 `0o444` 并**尽力而为（best-effort）**调用 `chattr +a`（若无 `CAP_LINUX_IMMUTABLE` 权限或文件系统不支持则静默忽略）。该机制用于防意外覆写加固，**并非**可抵御本地特权用户篡改的硬件级防线。

---

## 五、 线性里程碑归约与 5D 欧氏流形摘要

### 5.1 线性里程碑归约 (`HierarchicalHistoryRollup`)
[`../crates/fg-topology/src/history_rollup.rs`](../crates/fg-topology/src/history_rollup.rs) 将一组 SubAgent 紧凑 `AuditRecord` **线性聚合**为 1 条 `< 350B` 的 Card 里程碑记录：累加净质量增量与违规计数、继承首条 `prev` 与末条 `rev` 指纹并重签。该归约为**有损汇总**（不含 K-Means 聚类或可逆还原），且因紧凑记录缺少样本分母，汇总结果实测试验数为 0 并省略 `mut_kill`。

### 5.2 三柱综合快照 (`TrinityManifoldEvaluator`)
[`../crates/fg-topology/src/manifold.rs`](../crates/fg-topology/src/manifold.rs) 汇总三项信息：
1. **紧凑链完整性**：校验 HMAC-SHA1 链从创世到末端的连续性；
2. **审验指标**：累计紧凑记录的瞬态分配数；缺少权威试验样本时将 `avg_mutant_kill_rate` 与 `bayesian_credit` 明确置为 `None`；
3. **5D 欧氏偏离度**：对输入向量 $[d_{\text{line}}, d_{\text{col}}, d_{\text{reuse}}, d_{\text{shared}}, d_{\text{payload}}]$ 计算相对 `(0, 0, 1, 0, 0)` 的标准欧氏距离；缺少校准模型时 `net_debt_delta` 置为 `None`。

### 5.3 CLI 命令面
```bash
taxis quality trace [--cell <id>] [--json]
taxis quality audit [--cell <id>] [--json]
taxis quarantine list [--all]
taxis quarantine show <quarantine_id>
taxis quarantine restore <quarantine_id>
taxis quarantine discard <quarantine_id>
```

---

## 六、 当前验证基线
- **内核子系统单向无环拓扑与零分配安全契约**：纯 Rust 原生命令 `taxis audit kernel --topology --boundary` 校验 `10` 个 crate 拓扑与 `689` 个 `.rs` 文件全部通过（零 Node.js 依赖；历史早期基线为 `559` 个文件）；
- **回归测试套件与静态检查**：全工作区 `cargo test --workspace`（`1,572` 项）、`npm test`（`83` 项）、双特性 `cargo clippy --workspace --all-targets -- -D warnings` 与 `cargo fmt --all -- --check` 均纳入实测验证。
