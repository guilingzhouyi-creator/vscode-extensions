# 15. 泛化双轨文件分类、三层细粒度自定义钩子、结构化日志 GC 与松散对象数学定位

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`crates/fg-core/src/models/hygiene_profile.rs`](../crates/fg-core/src/models/hygiene_profile.rs)、[`crates/fg-core/src/models/file_taxonomy/`](../crates/fg-core/src/models/file_taxonomy/mod.rs)、[`crates/fg-core/src/models/custom_hook/`](../crates/fg-core/src/models/custom_hook/mod.rs)、[`crates/fg-core/src/models/log_retention.rs`](../crates/fg-core/src/models/log_retention.rs)、[`crates/fg-core/src/models/branch_policy/payload.rs`](../crates/fg-core/src/models/branch_policy/payload.rs)、[`crates/fg-gate/src/hook_dispatch.rs`](../crates/fg-gate/src/hook_dispatch.rs)、[`crates/fg-storage/src/log_gc/`](../crates/fg-storage/src/log_gc/mod.rs)、[`src/bin/taxis_cmd/custom_hook_runner.rs`](../src/bin/taxis_cmd/custom_hook_runner.rs)、[`src/bin/taxis_cmd/pipeline_hooks.rs`](../src/bin/taxis_cmd/pipeline_hooks.rs)
> **关联规约**：[`11-taxc-native-container-and-repo-layout.md`](11-taxc-native-container-and-repo-layout.md)、[`13-policy-vault-authority-and-promotion-security-model.md`](13-policy-vault-authority-and-promotion-security-model.md)
> **领域治理规则**：`FGT-COR-001`、`FGT-POL-001`、`FGT-GAT-001`、`FGT-STO-001`、`FGT-PRF-001`、`FGT-SAF-001`

---

## 1. 分级代码卫生配置（`HygieneProfile`）与 16 位能力掩码（`HygieneCapabilities`）

为解除“分支/提交分形档位”与“代码卫生严格度”之间的强耦合，使异构外部工程（如前端 JS 工程、Shader/游戏引擎、Protobuf 协议仓等）无需放弃 Taxis 原生容器与钩子编排即可按需定制治理强度，[`crates/fg-core/src/models/hygiene_profile.rs`](../crates/fg-core/src/models/hygiene_profile.rs) 引入独立的 `HygieneProfile` 与 16 位 `HygieneCapabilities` 位掩码。

### 1.1 四档命名卫生配置（`HygieneProfile`）

| 档位 | 二进制值 | CLI 标识 | 默认启用能力（`default_capabilities()`） | 典型适用场景 |
| :--- | :---: | :--- | :--- | :--- |
| **`Minimal`** | `0` | `minimal` | `EMPTY`（仅保留 Layer 0 内核不变量：路径越狱隔离、工作树作用域与保险箱完整度） | 仅需原生容器、自定义钩子或最小化 Git 兼容流量的仓库 |
| **`Relaxed`** | `1` | `relaxed` | `CONFLICT_MARKERS \| SECRET_SCAN`（并保留字节上限；放行 `.js` 与未知文本后缀） | 遗留代码库或快速原型仓，仅守住冲突标记与硬编码密钥底线 |
| **`Standard`** | `2` | `standard` | `CONFLICT_MARKERS \| SECRET_SCAN \| ELOC_BOUNDS \| AST_DEEP_AUDIT` | 通用生产工程：允许 `.js` 与未知扩展名，同时启用 AST 与 ELOC 治理 |
| **`Strict`** | `3` | `strict` | `ALL_BITS`（全部 10 项已定义能力位全开，默认值） | Taxis 自举工作区与高安全内核仓：禁止未覆盖 `.js` 与未知后缀，强制密度与热循环分配门禁 |

### 1.2 16 位能力掩码（`HygieneCapabilities(u16)`）

| Bit | 常量名 | CLI 标志名 | 门禁职责 |
| :---: | :--- | :--- | :--- |
| `0` | `CONFLICT_MARKERS` | `conflict-markers` | 检测暂存文本中的未解冲突标记 |
| `1` | `SECRET_SCAN` | `secret-scan` | 扫描源码/配置中的硬编码密钥与凭据（`HC-SECRET`） |
| `2` | `ELOC_BOUNDS` | `eloc-bounds` | 强制单文件与批提交差分 ELOC 上下界 |
| `3` | `DENSITY_GUARD` | `density-guard` | 强制 5D 有效代码 / TSPR 密度门禁 |
| `4` | `AST_DEEP_AUDIT` | `ast-deep` | 对支持 AST 方言的文件执行 `syn`/`oxc` 等原生结构审计 |
| `5` | `TRAMPOLINE_GUARD` | `trampoline-guard` | 检测退化单行转发包装器（`HYG-WRAP-002`） |
| `6` | `LOOP_ALLOC_GUARD` | `loop-alloc-guard` | 检测热循环体瞬态堆分配（`FGT-PRF-001`） |
| `7` | `STRICT_UNKNOWN_EXT` | `strict-unknown-ext` | 严格模式下拒收未显式注册的未知扩展名 |
| `8` | `STRICT_NO_JS` | `strict-no-js` | 严格模式下拒收未覆盖的 `.js/.jsx/.mjs/.cjs` |
| `9` | `ADMISSION_FLOOR` | `admission-floor` | 强制经验换手率准入下界 |
| `10..15` | *保留位* | — | 未来能力扩展；`HygienePolicy::validate` 闭环拒绝未知保留位 |

`HygienePolicy { profile, enable_mask, disable_mask }` 以 5 字节紧凑二进制嵌入 TXPF v4 载荷，`HygienePolicy::validate` 闭环强制约束 `enable_mask & disable_mask == 0` 且拒绝未知保留位；实际生效能力按以下公式合成（在默认档位基础上叠加 `enable_mask` 后再扣除 `disable_mask`）：

$$\text{effective} = (\text{profile.default\_capabilities}() \mid \text{enable\_mask}) \ \& \ \neg\text{disable\_mask}$$

---

## 2. 双轨文件分类模型（`FileTaxonomyPolicy`）

为满足打包发行版（dist）开发者在不重新编译内核的前提下注册任意领域文件类型，[`crates/fg-core/src/models/file_taxonomy/`](../crates/fg-core/src/models/file_taxonomy/mod.rs) 将**审查通道（Audit）**与**工作树投影通道（Projection）**彻底正交解耦。

### 2.1 正交通道与分析方言

| 维度 | 枚举与枚举值（`repr(u8)`） | 语义说明 |
| :--- | :--- | :--- |
| **审查通道** (`AuditTreatment`) | `Exempt(0)` / `BinaryBounded(1)` / `SecretAndConflict(2)` / `TextEloc(3)` / `AstDeep(4)` | 控制 `AutoAuditHook` 与 `HygieneConflictHook` 对文件执行免审、仅字节上限、密钥+冲突扫描、文本 ELOC 或深度 AST 审计 |
| **投影通道** (`ProjectionTreatment`) | `Excluded(0)` / `VirtualOnly(1)` / `SharedReadOnly(2)` / `Writable(3)` | 控制 `worktree_projection::preflight` 是否彻底排除、仅虚拟只读可见、共享只读（不占 Agent 可写配额）或可写物化 |
| **分析方言** (`AnalyzerDialect`) | `None(0)` / `Rust(1)` / `TypeScript(2)` / `Python(3)` / `GdScript(4)` / `Shell(5)` / `PowerShell(6)` / `Go(7)` / `GenericText(8)` / `ConfigManifest(9)` | 将文件路由至对应的语法/配置分析器，而不依赖硬编码扩展名分支 |

例如，项目可通过以下命令将 `.proto` 声明为“共享只读投影 + 密钥/配置审查”，将 `BUILD.bazel` 声明为“仅虚拟投影”：

```bash
taxis policy ext set .proto --kind source --audit secret --projection shared-ro --dialect config
taxis policy ext set exact:BUILD.bazel --kind doc --projection virtual
taxis policy ext inspect api/order.proto --json
taxis policy ext inspect svc/BUILD.bazel --json
```

### 2.2 四级匹配优先级与双引擎复杂度保证

注册键（最大长度 `MAX_EXTENSION_KEY_LEN = 48`）经 `normalize_extension_key` 规范化为小写 ASCII，支持 4 类模式并按严格优先级匹配：

1. **精确文件名**（`exact:<name>` 或内置特殊文件名如 `cargo.lock`、`dockerfile`）；
2. **文件名前缀**（`prefix:<stem>`，按最长前缀优先确定性匹配，如 `prefix:.env.`）；
3. **复合扩展名**（如 `.d.ts`、`.tar.gz`）；
4. **单扩展名**（如 `.rs`、`.proto`、`.wgsl`）。

性能分层设计：
- **单路径查询（零堆分配 $O(\log K)$）**：[`catalog.rs`](../crates/fg-core/src/models/file_taxonomy/catalog.rs) 中的 `SPECIAL_FILENAME_RULES`、`COMPOUND_EXT_RULES`、`DEFAULT_EXT_RULES` 在编译期严格按 ASCII 字典序排列；保险箱中的 `overrides` 在写入与解码时强制维持严格升序，[`matcher.rs`](../crates/fg-core/src/models/file_taxonomy/matcher.rs) 使用栈上 48 字节缓冲 `[u8; MAX_EXTENSION_KEY_LEN]` 完成零堆分配二分查找。
- **高基数批扫描（预编译 $O(1)$）**：面对 $50{,}000+$ 文件的工作树投影预检，[`CompiledTaxonomyIndex::compile`](../crates/fg-core/src/models/file_taxonomy/compiled_index.rs) 将内置表与保险箱覆盖规则一次性合并为 `exact_map`、`ext_map`（哈希表）及长度降序 `prefix_rules`，批内每个路径以 $O(1)$、零分配完成分类，再经 `apply_hygiene_modulation` 结合当前 `HygieneCapabilities` 调制未覆盖规则。

---

## 3. TXPF Schema v4 二进制策略保险箱与 `RepoMode::Normal` 可选接入

### 3.1 TXPF Schema v4 载荷格式（废除 v2/v3 遗留版本）

[`crates/fg-core/src/models/branch_policy/payload.rs`](../crates/fg-core/src/models/branch_policy/payload.rs) 将加密保险箱载荷升级为 **`POLICY_PAYLOAD_SCHEMA_VERSION = 4`**，且解码器采取**闭环拒绝（fail-closed）**：凡 `schema_version != 4`（含已退役的 v2/v3）、截断帧、未排序扩展键或存在尾部多余字节的载荷一律返回 `FractalError::PolicyViolation`，绝不隐式降级。`.taxis/` 内保持零 JSON 策略文件不变量。

```text
SealedPolicyPayload (TXPF Schema v4, Little-Endian, encrypted + HMAC-SM3 in .taxis-policy.txp)
├── [0..2]   schema_version      : u16 = 4
├── [2..18]  repo_id             : [u8; 16] (bound to repo.txc META & .taxis-policy.seal)
├── [18..26] revision            : u64 (monotonic)
├── [26]     commit_floor        : u8  (EnforcementTier)
├── [27]     branch_floor        : u8  (BranchEnforcementTier)
├── [28]     locked_by_authority : bool
├── [29..37] updated_at_secs     : i64
├──          branch_spec         : BranchPolicySpec (canonical leaf, kebab, cells, aliases, facade, forbidden)
├──          hygiene_policy      : HygienePolicy (profile: u8, enable_mask: u16, disable_mask: u16)
├──          file_taxonomy       : FileTaxonomyPolicy (strict_unknown: bool, sorted ExtensionRule[] w/ dual-track)
├──          limit_overrides     : FractalLimitOverrides (4-tier projection & commit batch bounds)
├──          custom_hooks        : CustomHookRegistry (count: u16 <= 32, sorted by (priority, id))
└──          log_retention       : LogRetentionPolicy (15 bytes: auto_gc, ±N anomaly, 7d lossy, 14d expire, hot bytes)
```

### 3.2 `RepoMode::Normal` 可选（Opt-In）策略保险箱支持

仓库模式 `RepoMode`（`Normal` vs `Strict`）仍在 `taxis init` 时写入 `repo.txc` `META` 节并保持不可切换。但为了使非分形、Git 等价工作流同样能够享用双轨分类、自定义生命周期钩子与日志 GC 策略，`PolicyVaultStore` 对 `RepoMode::Normal` 采用**零负担按需接入（opt-in）**：
- **默认无保险箱**：`taxis init --normal` 不强制创建 `.taxis-policy.txp`；当保险箱不存在时，`PolicyVaultStore::load_state` 返回 `UninitializedExternal`（而非 `MissingAfterInit`），常规 Git 等价命令零门禁仪式直接通行；
- **显式按需接入**：当开发者在 `Normal` 仓库中显式初始化策略保险箱（以 `BranchEnforcementTier::Native` 与 `HygieneProfile::Minimal`/`Standard` 配置）并注册自定义钩子时，内核通过 `load_vault_hook_bundle` 与 `dispatch_lifecycle_phase` 自动在细粒度生命周期阶段触发已签名自定义钩子，而不强制引入分形分支命名或晋级仪式。

---

## 4. 16 阶段细粒度钩子生命周期、三层严格优先级与六重受限执行契约

### 4.1 正交于分形层级的 16 个生命周期阶段（`HookPhase`）

[`crates/fg-core/src/models/custom_hook/phase.rs`](../crates/fg-core/src/models/custom_hook/phase.rs) 定义了 16 个覆盖仓库全生命周期的细粒度挂点，与分形晋级层级（`HookTier` / `HookTierFilter`）完全正交（`HookTierFilter::Any` 可在非分形仓库直接触发）：

| 编号 | `HookPhase` | CLI 名称 | 阻断语义 | 防篡改封印 | 典型触发点 |
| :---: | :--- | :--- | :---: | :---: | :--- |
| `0` | `PreStage` | `pre-stage` | Blocking | 是 | `add` / `stage` 写入索引前 |
| `1` | `PostStage` | `post-stage` | Advisory | 否 | 索引暂存完成后（仅遥测） |
| `2` | `PreCommit` | `pre-commit` | Blocking | 是 | 物化提交树与对象前 |
| `3` | `CommitMsg` | `commit-msg` | Blocking | 是 | `commit` / `amend` 消息语法与 trailer 校验 |
| `4` | `PostCommit` | `post-commit` | Advisory | 否 | 提交持久化完成后（仅遥测） |
| `5` | `PreWorktreeProject` | `pre-worktree-project` | Blocking | 是 | `worktree add` / `reslice` 投影物化前 |
| `6` | `PostWorktreeProject` | `post-worktree-project` | Advisory | 否 | 工作树投影完成后（仅遥测） |
| `7` | `PreCheckout` | `pre-checkout` | Blocking | 是 | `checkout` / `switch` / `restore` 改写工作树前 |
| `8` | `PreMerge` | `pre-merge` | Blocking | 是 | 三方合并执行前 |
| `9` | `OnConflict` | `on-conflict` | Blocking | 是 | 检测到冲突后、代数/手工求解前 |
| `10` | `PostMerge` | `post-merge` | Advisory | 否 | 合并提交完成后（仅遥测） |
| `11` | `PreRebase` | `pre-rebase` | Blocking | 是 | `rebase` / `cherry-pick` / `revert` 重放前 |
| `12` | `PreRefUpdate` | `pre-ref-update` | Blocking | 是 | 任何引用创建、推进、强推或删除前 |
| `13` | `PreCheckpointPromote` | `pre-checkpoint-promote` | Blocking | 是 | VFS 叠加层或检查点晋升为持久状态前 |
| `14` | `PrePromotion` | `pre-promotion` | Blocking | 是 | 分形跨级晋级（`SubToCard`/`CardToCell`/`CellToTrunk`） |
| `15` | `PreExchange` | `pre-exchange` | Blocking | 是 | `bundle create` / `push` / `unarchive` 跨边界交换前 |

### 4.2 严格三层调度优先级（`Layer 0 -> Layer 1 -> Layer 2`）

[`HookPipeline::evaluate_phase_layered`](../crates/fg-gate/src/hook_dispatch.rs) 强制执行不可逆的三层串联优先级：

1. **Layer 0（无条件内核不变量）**：`fgt-kernel-path-jail`（`fg_core::validate_repo_relative_path`）与 `WorktreeScopeHook`（`is_layer0_invariant() == true`）。**立即短路返回**：任何 Layer 0 阻断均不可被 `--no-verify` 跳过，也绝不能被 Layer 2 自定义钩子的 `Pass` 覆盖。
2. **Layer 1（受 `HygieneProfile` 调制的内置治理钩子）**：按 `(phase, tier)` 匹配 `HygieneConflictHook`、`AutoAuditHook`、`CommitMessageGuard`、`DiffBoundsGovernor` 等内置引擎。在非阻断阶段（`Post*`）自动降级为 `Warn`。
3. **Layer 2（TXPF v4 保险箱认证的自定义钩子）**：按 `(priority, id)` 确定性升序调度，支持按 `tier_filter`、`target_audit_mask`、`target_projection_mask`、`target_extensions` 过滤；支持三种运行时：
   - **`InProcessDeclarative`**（零子进程进程内匹配：`ForbidPathPrefix`、`ForbidPathSuffix`、`ForbidContentSubstring`、`RequireCommitTrailer`、`MaxFileBytes`）；
   - **`ConstrainedCommand`**（受内核 6 重硬约束的直连子进程）；
   - **`WasmReserved`**（未来 Wasm 组件沙箱占位，当前闭环拒绝 `FGT-HOOK-WASM-UNSUPPORTED`）。

### 4.3 六重受限自定义钩子执行契约（`ConstrainedCustomHookRunner`）

所有 `ConstrainedCommand` 钩子仅能由经人类 `AuthoritySecret` 鉴权的 `taxis policy hook add` 写入 `.taxis-policy.txp`（永不读取未认证 `.taxis/hooks/` 目录），执行时受 [`src/bin/taxis_cmd/custom_hook_runner.rs`](../src/bin/taxis_cmd/custom_hook_runner.rs) 强制施加以下 6 重安全边界：

1. **零 Shell 展开与路径隔离**：使用 `Command::new(program).args(args)` 直接派生，拒绝一切 shell 元字符（`; | & \` $ > <`）、`..` 路径逃逸及指向 `.taxis/` 内部路径的程序；未提供 `pinned_sm3` 时禁止裸调用 `sh/bash/cmd/pwsh/powershell`（`FGT-SEC-HOOK-SHELL`）。
2. **SM3 恒定时间完整性钉扎（`pinned_path` + 前后双检）**：配置 `--pin-file` 后，保险箱在 `CustomHookRuntime::ConstrainedCommand` 中同时持久化规范化的相对路径 `pinned_path` 与期待摘要 `pinned_sm3`；运行**前**与运行**后**均对精确的 `pinned_path` 目标重新计算 SM3 摘要并以恒定时间 `ct_eq_bytes` 比对（压窄 TOCTOU 窗口）。哪怕 1 字节被篡改，即便钩子配置为 `--mode advisory-warn`，内核也强制以 **`FGT-SEC-HOOK-TAMPER`** 闭环阻断并向 `diagnostics/anomalies/` 写入不可自动 GC 的安全异常记录。
3. **凭据净化环境（`env_clear()`）**：子进程清空继承环境，仅放行最小系统运行键（`SAFE_BASE_ENV_KEYS`）与注册表显式白名单 `allowed_env_keys`；`is_forbidden_env_key` 强制剥离 `TAXIS_AUTHORITY_SECRET` 及任何含 `SECRET`/`TOKEN`/`PASSWORD`/`PRIVATE_KEY` 或 `SSH_`/`GPG_`/`AWS_` 前缀的变量，并注入只读标志 `TAXIS_HOOK_CONSTRAINED=1`。
4. **只读标准输入 JSON 协议**：上下文仅通过 `stdin` 传递（`schema: "taxis-hook-input/v1"`，含 `hook_id`、`phase`、`tier`、`source_ref`、`target_ref`、`actor`、`commit_message`、`matched_files`），子进程可输出结构化 `{ "verdict": "pass|warn|skip|block", "reason": "..." }` 或以退出码表决。
5. **进程树隔离、硬超时与输出上限**：通过 `ProcessTreeGuard`（Windows Win32 Job Object / POSIX 进程组）托管子进程树；超时范围限定 `50..=30_000 ms`（默认 `5_000 ms`），超时强杀整棵进程树并记录 `FGT-HOOK-TIMEOUT`；`stdout`/`stderr` 读取硬帽限定 `1024..=65_536` 字节（64 KiB）。
6. **只读阶段防篡改封印（`ContainerSeal`）**：在所有 `requires_anti_mutation_seal()` 阻断阶段执行前后，内核对 `.taxis/repo.txc` 与 `.taxis-policy.txp` 的 `(len, mtime_nanos)` 采样对比；若自定义钩子越权篡改容器或策略保险箱，立即以 `FGT-SEC-HOOK-MUTATION` 阻断并记录安全异常。

---

## 5. JJ 风格 AI 紧凑结构化操作日志与 7d/14d 渐进磁盘 GC（含 ±3d 异常免疫钉扎）

### 5.1 面向 Agent Token 预算的单行紧凑视图

[`crates/fg-storage/src/log_gc/`](../crates/fg-storage/src/log_gc/mod.rs) 将运行操作与门禁遥测记录为双分区结构化日志：
- 常规滚动日段：`.taxis/diagnostics/ops/YYYY-MM-DD.ndjson`（老化压缩后转为 `YYYY-MM-DD.lzc`）；
- 异常免疫分区：`.taxis/diagnostics/anomalies/anom-YYYY-MM-DD.ndjson` 与锚点窗口表 `windows.ndjson`。

`StructuredOpLogRecord::format_agent_line` 借鉴 Jujutsu（JJ）图形化日志密度，将每条记录压缩至 **~15–25 Tokens**：

```text
@ op-hot01 11-24T12:00Z commit       OK   core/main "commit payload"
! op-anom1 11-09T12:00Z pre-commit   ANOM [FGT-SEC-HOOK-TAMPER] core/main [ANOMALY±3d] "tamper detected"
+ op-pre01 11-07T12:00Z commit       OK   core/main [PINNED-CTX] "preceding commit"
~ 2026-11-16 [LOSSY S1-FOLD -92%disk] ops=12 mut=4 warn=0 | commit:OKx4 status:OKx8
```

前缀图符语义：`@` 最新常规操作、`o` 历史常规操作、`!` 异常/阻断记录、`+` 被异常窗口钉扎的上下文记录、`~` 7–14 天有损压缩日摘要。

### 5.2 ±3 天双向异常免疫钉扎与 7d/14d 渐进磁盘回收

策略参数密封于 TXPF v4 `LogRetentionPolicy`（默认值：`auto_gc_enabled = true`、`anomaly_window_days = 3`、`lossy_compress_after_days = 7`、`expire_after_days = 14`、`max_hot_disk_bytes = 4 MiB`），通过 `taxis policy log-gc set` 可调：

1. **±3 天过去与未来双向钉扎（GC 完全免疫）**：
   - 当任何 `LogOutcome::Anomaly` 或 `LogOutcome::Blocked` 写入时，引擎记录窗口 $[T_a - N\text{d},\ T_a + N\text{d}]$ 至 `diagnostics/anomalies/windows.ndjson`，并立即回扫 `diagnostics/ops/` 将窗口内**过去**相邻常规操作以 `LogRecordClass::AnomalyContext` 复制到 `diagnostics/anomalies/anom-YYYY-MM-DD.ndjson`；
   - 此后落入 $[T_a,\ T_a + N\text{d}]$ 的**未来**常规操作在写入时自动同步镜像一份到 `diagnostics/anomalies/anom-YYYY-MM-DD.ndjson`；
   - `run_tiered_disk_gc` 永不压缩或删除 `diagnostics/anomalies/` 下任何文件，即便其年龄已超过 14 天。
2. **三段式常规日志生命周期（`diagnostics/ops/`）与热区字节预算提前滚动**：
   - **热区（$< 7\text{d}$）**：保留完整 `.ndjson` 全保真记录；当热区未压缩 `.ndjson` 累计体积超过 `max_hot_disk_bytes`（默认 `4 MiB`）时，`run_tiered_disk_gc` 自动按日期从最旧的非当日热段开始**提前滚动压缩（early-roll）**为 `Stage1Folded` `.lzc` 归档，直至热区磁盘占用回落到预算以内；
   - **有损高压缩渐进衰减区（$7\text{d} \le \text{age} < 14\text{d}$）**：编码为 `TXLG` 魔数 + `flate2` Zlib 压缩的 `.lzc` 归档并删除原始 `.ndjson`，随进度百分比 $p = \lfloor(\text{age} - 7) \times 100 / (14 - 7)\rfloor$ 分三阶段递增丢弃低价值细节：
     - `Stage1Folded`（$p < 40\%$）：按 `(cmd, outcome, is_mutating)` 折叠计数与首尾时间戳；
     - `Stage2MutatingOnly`（$40\% \le p < 70\%$）：仅保留状态变更操作与告警桶，丢弃纯读常规记录；
     - `Stage3DailySkeleton`（$p \ge 70\%$）：坍缩为仅含当日计数骨架（`buckets = []`），物理磁盘占用递减；
   - **自然过期区（$\text{age} \ge 14\text{d}$）**：常规 `.ndjson`/`.lzc` 直接从磁盘删除释放空间。
3. **可控开关**：当策略设置 `auto_gc_enabled = false` 时，常规自动 GC 返回 `skipped_disabled = true` 不做磁盘变更，直至管理员显式传入 `--force` 手动触发。

---

## 6. Taxis 松散文件的架构与数学定位（仅作架构定位——本阶段暂不实现）

> **范围声明（Positioning Only — Not Implemented in This Phase）**：本节仅确立 `.taxis/` 目录下松散文件的系统架构边界与数学模型定位，作为后续统一大型单体仓库（Monorepo）子树投影与单 OID 网络同步演进的理论基线；**本阶段不实现远程按需拉取（promisor fetch）、部分克隆（partial clone）或分布式对象同步协议**。

### 6.1 `.taxis/` 物理文件分类清册：单一可变容器 vs 松散文件

Taxis 并非“将所有字节塞进单个巨石文件”，而是采用**元数据单容器化 + 内容寻址对象与瞬态状态分区松散化**的混合存储架构：

| 路径 | 形态 | 可变性 | 一致性/并发机制 | 架构定位 |
| :--- | :--- | :---: | :--- | :--- |
| `.taxis/repo.txc` | TAXC v2 单体二进制容器 | 可变 | `repo.txc.lock` 排他锁 + 原子替换 | 仓库全局低体积控制面（`META`/`REFS`/`CONF`/`INDX`/`OPLG`/`PROM`/`WKTR`/`WKFL`） |
| `.taxis/objects/<xx>/<oid>` | **松散内容寻址对象**（及后续 pack） | **严格不可变** | 内容哈希寻址 + 原子临时文件重命名（**无锁并发**） | 数据面真源：Blob / Tree / Commit / Tag Merkle DAG 节点 |
| `.taxis/journal/` | WAL 预写日志松散文件 | 追加/提交后回收 | 单事务唯一 ID 原子落盘 | 崩溃恢复保护窗，避免半写污染 `repo.txc` |
| `.taxis/projections/<wt_id>/` | 链接工作树私有松散控制文件 | 局部可变 | 按工作树 ID 隔离（无跨工作树写争用） | 隔离各 Agent 工作树的 `HEAD`、`index.txi` 与 `workflow.txw` |
| `.taxis/.taxis-policy.{txp,seal}` | 加密二进制保险箱 + 封印 | 低频鉴权可变 | `AuthoritySecret` + `HMAC-SM3` + `repo_id` 绑定 | 安全控制面，独立于常规提交事务避免意外覆盖 |
| `.taxis/diagnostics/{ops,anomalies}/` | 按日切分的松散日志与 `.lzc` | 追加 / GC 回收 | 分区隔离 + 7d/14d 自动 GC + ±3d 免疫 | 可观测性副面，永不膨胀核心容器 `repo.txc` |
| `.taxis/blackboard/`、`.taxis/quarantine/` | 协作意图租约 / 检疫快照 | 局部可变 | `QuarantineFileLock` 等独立细粒度锁 | 多 Agent 协同与异常隔离副面 |

将大体积内容对象保留在 `.taxis/objects/` 外部松散存储（而非塞入 `repo.txc`），从根本上保证了 `repo.txc` 始终维持在 KB–MB 级可快速原子重写体量，且多 Agent 并发写入 Blob/Tree 对象时完全绕开全局 `repo.txc.lock` 瓶颈。

### 6.2 不可变内容寻址松散对象的并半格（Join-Semilattice）性质

记内容寻址对象全集为：

$$\mathcal{O} = \left\{ (h, \tau, b) \;\middle|\; h = H\big(\mathrm{hdr}(\tau, |b|) \parallel b\big) \right\}$$

其中 $\tau \in \{\text{blob}, \text{tree}, \text{commit}, \text{tag}\}$，$b \in \{0,1\}^*$ 为规范化载荷，$H$ 为抗碰撞密码哈希函数。任意本地对象库状态均对应幂集 $\mathcal{P}(\mathcal{O})$ 中的一个有限子集 $A \subseteq \mathcal{O}$。

在集合并运算 $\cup$ 下，代数结构 $(\mathcal{P}(\mathcal{O}), \cup)$ 构成一个**有界并半格（Join-Semilattice）**，满足：

1. **幂等律（Idempotence）**：$A \cup A = A$ — 同一对象重复写入、重试传输或被多个工作树并发落盘时结果完全等价；
2. **交换律（Commutativity）**：$A \cup B = B \cup A$ — 对象到达本地磁盘的先后顺序不影响最终对象库状态；
3. **结合律（Associativity）**：$(A \cup B) \cup C = A \cup (B \cup C)$ — 多源合并与分批导入天然满足 CRDT 强最终一致性（SEC）；
4. **单调偏序**：定义 $A \le B \iff A \subseteq B$，则对象写入仅沿半格单调上升，彻底消除读写竞争（除离线 GC 垃圾回收窗口外）。

该并半格性质使得每个松散文件 `.taxis/objects/<xx>/<oid>` 都成为自校验、无状态、可自由复制与并集的纯数学值，而非依赖局部位置或锁顺序的可变记录。

### 6.3 面向未来的统一 Monorepo Merkle 子树投影与单 OID 网络同步（未来演进定位）

基于 $(\mathcal{P}(\mathcal{O}), \cup)$ 这一代数底座，Taxis 在后续阶段可无缝演化出两项大型单体仓库关键能力（**本阶段仅作数学与架构定位，尚未实现**）：

1. **统一 Monorepo Merkle 子树投影 $\pi_S(T)$**：
   - 设根提交指向完整 Merkle 树 $T$，某 Agent 工作树的作用域谓词为 $S$（由 `ScopeProjection` 与 `ProjectionTreatment` 联合诱导）。
   - 定义同态投影算子 $\pi_S(T)$：沿 $T$ 自顶向下裁剪，凡整个目录子树与 $S$ 不相交（`!S.intersects(dir)`）的分支在边界处直接保留原始子树节点引用（或以占位子树 OID 表达），无需遍历或物化其内部叶节点；凡落入 $S$ 内的目录才递归展开。
   - 当 Agent 在工作树内完成局部修改生成新子树 $T'_S$ 时，只需沿祖先路径向上重算 $O(\text{depth})$ 个树对象并与未触及的原始兄弟子树 OID 拼接，即可无拷贝重构全局一致的新根树 $T'$，从而以极低本地磁盘与内存开销支撑百万文件级 Monorepo。

2. **单 OID 按需网络同步、部分克隆（Partial Clone）与 Promisor 拉取**：
   - 设远端引用闭合集为 $\mathrm{reach}(R_{\text{remote}}) \subseteq \mathcal{O}$，本地已有对象集为 $O_{\text{local}} \subseteq \mathcal{O}$。
   - 借助并半格 $(\mathcal{P}(\mathcal{O}), \cup)$ 的单调性与自校验性，客户端在未来可仅拉取目标作用域 $S$ 所需的最小闭包差集：

     $$\Delta_S(R_{\text{remote}}, O_{\text{local}}) = \mathrm{reach}\big(\pi_S(T_{R_{\text{remote}}})\big) \setminus O_{\text{local}}$$

   - 任何按需缺页（例如跨作用域读取未物化文件的虚拟视图或延迟检出）均退化为**单 OID 幂等点查** $O_{\text{local}}' = O_{\text{local}} \cup \{ o_h \}$：服务端仅需返回单个自校验对象字节流，客户端验证 $H(\mathrm{hdr}(\tau, |b|) \parallel b) = h$ 后原子落盘即可并入半格，天然兼容 CDN 缓存、断点续传、部分克隆与多副本去重。
