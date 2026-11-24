# 13. 策略保险箱、内置钩子管道与晋级鉴权安全模型

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`crates/fg-native/src/policy_vault/`](../crates/fg-native/src/policy_vault/mod.rs)、[`crates/fg-core/src/models/quarantine.rs`](../crates/fg-core/src/models/quarantine.rs)、[`crates/fg-gate/src/policy_floor.rs`](../crates/fg-gate/src/policy_floor.rs)、[`crates/fg-gate/src/diff_bounds/mod.rs`](../crates/fg-gate/src/diff_bounds/mod.rs)、[`crates/fg-gate/src/commit_guard/lexicon.rs`](../crates/fg-gate/src/commit_guard/lexicon.rs)、[`crates/fg-gate/src/commit_guard/lexicon_terms.rs`](../crates/fg-gate/src/commit_guard/lexicon_terms.rs)、[`crates/fg-gate/src/authority.rs`](../crates/fg-gate/src/authority.rs)、[`src/bin/taxis_cmd/pipeline_hooks.rs`](../src/bin/taxis_cmd/pipeline_hooks.rs)、[`crates/fg-topology/src/authorizer.rs`](../crates/fg-topology/src/authorizer.rs)、[`crates/fg-topology/src/audit_tree/mod.rs`](../crates/fg-topology/src/audit_tree/mod.rs)、[`ts/gate-bridge.ts`](../ts/gate-bridge.ts)
> **关联契约**：[`quality-evidence.md`](quality-evidence.md)

---

## 1. 加密二进制策略保险箱（`PolicyVaultStore`）

为防止工作区内的明文 JSON 策略文件被智能体随手修改以降级门禁门槛，Taxis 在 `fg-native/src/policy_vault/` 中实现了内核独占的加密二进制策略存储（不读取运行时 JSON 策略清单）：

### 1.1 物理文件与仓库绑定
- **主保险箱**：`<common_dir>/.taxis-policy.txp`（加密二进制 `SealedPolicyPayload`，附带 `HMAC-SM3` 认证标签）；
- **伴随封印**：`<common_dir>/.taxis-policy.seal`（记录并认证该仓库 `META` 节的 16 字节 `repo_id`）；
- **跨工作树定位**：`PolicyVaultStore::resolve_common_repo_dir` 沿 `<git_dir>/commondir` 追溯公共元数据目录，保证多工作树共享同一策略下限；
- **防移植与防篡改**：`load_state` 使用恒定时间比较 `fg_core::models::ct_eq_bytes` 核对 `repo.txc` `META.repo_id` 与 `.taxis-policy.seal` 的 `repo_id`，将另一个仓库的策略文件复制到当前仓库会触发 `TamperedOrCorrupt` 闭环拒收。

### 1.2 四态闭环状态机（`PolicyVaultState`）

| 状态 | 触发条件 | 系统行为 |
| :--- | :--- | :--- |
| **`Sealed`** | `.taxis-policy.txp`（`TXPF` v3，向后兼容读取 v2）与 `.taxis-policy.seal` 均存在、`repo_id` 一致且 `HMAC-SM3` 验签通过 | 正常加载策略下限、`FileTaxonomyPolicy` 原生后缀分类策略与 `FractalLimitOverrides` 四档工作树/批提交上下界 |
| **`MissingAfterInit`** | 仓库已含 `repo.txc` 或 `.taxis-policy.seal`，但 `.taxis-policy.txp` 被删除 | **闭环拒绝**（严禁静默降级为宽松策略），提示经授权执行 `taxis policy init` 重建 |
| **`TamperedOrCorrupt`** | 魔数、长度、`HMAC-SM3` 失败或 `repo_id` 失配 | **闭环拒绝**，返回结构化路径与损坏原因 |
| **`UninitializedExternal`** | 外部裸目录，既无 `repo.txc` 也无 `.taxis-policy.{seal,txp}` | 按未初始化外部目录处理，不隐式伪造 Taxis 保险箱 |

### 1.3 检疫区并发锁与原子隔离（`QuarantineFileLock`）
[`crates/fg-core/src/models/quarantine.rs`](../crates/fg-core/src/models/quarantine.rs) 中的 `QuarantineFileLock` 通过独占 `.quarantine.lock` 锁文件串行化 `.taxis/quarantine/quarantine_registry.json` 的读写修改周期：针对 Windows NTFS `DELETE_PENDING` / 共享竞争引发的瞬态 `PermissionDenied`（`raw_os_error` `5 | 32 | 33`）与 Unix `EINTR` 提供有界退避重试（`MAX_TRANSIENT_RETRIES = 25`，2–50 ms，5 s 超时），配合 `write_file_atomic` 与 PID + 原子序号 + 熵标签生成防碰撞隔离 ID。

---

## 2. 纯 Rust 内置钩子管道、`fg-gate` 硬化包络与 TS 门禁对齐

早期桥接 `.git/hooks/*` 外部 shell 子进程的模块（`crates/fg-gate/src/git_hook/*`、`src/bin/taxis_cmd/git_hooks.rs`）已全部删除。当前提交与原位解压链路统一经 [`src/bin/taxis_cmd/pipeline_hooks.rs`](../src/bin/taxis_cmd/pipeline_hooks.rs) 在进程内调用 `HookPipeline::with_full_options`（并始终强制挂载 `WorktreeScopeHook`，即使传入 `--no-verify` 也不可跳过工作树越界/Strict 禁用后缀校验）：
- **消除外部依赖、零 TOCTOU 索引审查与硬化 AST/密钥/污点检测**：不再派生 `.git/hooks/*` 子进程；`commit.rs` 通过 `collect_staged_hook_blobs` 构建 `HookContext::staged_blobs` 内存快照，使 `HygieneConflictHook` 与 `AutoAuditHook` 直接读取已写入对象库的索引快照内容并运行密钥/污点扫描（`merge.rs` 亦在严格策略下经 `verify_human_authority` 与干净合入增量扫描 `check_single_merge_blob` 对齐同等防守）；内核 AST 与规则审查（`fg-gate::audit_engine`）涵盖 `oxc_parser`（同时支持 `.ts/.tsx/.mts/.cts` 与 `.js/.jsx/.mjs/.cjs` `SourceType::unambiguous()`、成员 `*.execSync` 规则 `SEC-VUL-002` 与 `ExportNamed`/`ExportAll` 循环检测）、Rust `syn` AST（遍历 `visit_impl_item_fn`/`visit_trait_item_fn`、逐块 `// SAFETY:` 校验及非测试文件解析失败 `FGT-VRF-001` 闭环拒收）、两阶段 `AcMatcher` + 香农熵密钥扫描（`HC-SECRET`）以及有界（`TAINT_VISIT_LIMIT = 64`）Shell 污点传播（`GUARD-DESTR-001` / `GUARD-VAR-001`）。
- **二进制后缀分类与配额配置（零 JSON）**：[`crates/fg-core/src/models/file_taxonomy/mod.rs`](../crates/fg-core/src/models/file_taxonomy/mod.rs) 与 [`crates/fg-core/src/models/fractal_limits/mod.rs`](../crates/fg-core/src/models/fractal_limits/mod.rs) 经 `taxis policy ext|limits` 写入加密 `.taxis-policy.txp`（`TXPF` v3，零 JSON 落盘），自动区分 `SourceCode`、`Documentation` 与 `InvalidOther`；
- **受保护主干默认沙箱重定向**：在 `Edition::Engineering` 默认策略下，当 `HEAD` 指向受保护主干（如 `refs/heads/main`）且调用方未提供合法人类提权凭证时，`taxis commit` 默认重定向写入沙箱分支 `refs/fractal/cell/cell-default/main` 并发出明确提示，不直接推进 `refs/heads/main`；
- **提交信息结构与词库拆分**：[`CommitMessageGuard`](../crates/fg-gate/src/commit_guard.rs) 校验标题规范、`[Project]`、`[Why]`、`[Added]`/`[Changed]`/`[Fixed]`（`fix` 类型提交必须使用 `[Fixed]`）与 `[Verification]` 证据；[`lexicon.rs`](../crates/fg-gate/src/commit_guard/lexicon.rs)（`< 700` ELOC）通过 `#[path = "lexicon_terms.rs"] mod lexicon_terms;` 将违禁词汇表拆入 [`lexicon_terms.rs`](../crates/fg-gate/src/commit_guard/lexicon_terms.rs)（`<= 240` ELOC），保持 100% `lexicon::scan` 与多词 DFA 对齐；
- **四档分形包络与 +50% 新增上限（`fg-gate::diff_bounds`）**：[`micro_envelope.rs`](../crates/fg-gate/src/diff_bounds/micro_envelope.rs)、[`batch_envelope.rs`](../crates/fg-gate/src/diff_bounds/batch_envelope.rs) 与 [`tier_envelope/mod.rs`](../crates/fg-gate/src/diff_bounds/tier_envelope/mod.rs) 强制 `SubAgent`/`AgentCard`/`IntegrationCell` 三级提交上限（默认批新增上限 +50%：`270/390`、`540/750`、`810/1080` 加权 ELOC）、最小文件数 `>= 1` 硬下界与按档位收紧的 Jeffreys 有效换手率下界（`<= 8.0 / 15.0 / 25.0`，连续低换手非 `fix` 微提交 `<= 3` 次熔断），并与全量零写入工作树预检（`QuotaGovernor::assert_projection_admitted`）协同工作；
- **TS 桥接与内核 Rust 静态一致性**：[`ts/gate-bridge.ts`](../ts/gate-bridge.ts) 与 `fg-gate` 同步行首锚定冲突标记、`.git`/`.taxis`/`.`/`..` 危险路径、生产 Rust `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!` 与无 `// SAFETY:` 证明的 `unsafe {`、热循环堆分配及 `160000` gitlink 40 位 hex OID 校验；配套脚本 [`.agents/skills/rust-engineering/scripts/validate-rust-conformance.js`](../../.agents/skills/rust-engineering/scripts/validate-rust-conformance.js) 进一步移除 `.lock().unwrap()`/`.read().unwrap()` 豁免，并对 `unsafe fn` 声明与 `unsafe {` 块统一强制要求前置 `// SAFETY:` 证明（跳过拆分后的 `*_tests.rs` 测试模块）。

---

## 3. 主干晋级与 HMAC-SM3 提权鉴权模型

主干晋级拆分为两阶段闭环：`taxis promotion request`（登记候选）与 `taxis promotion approve`（人类签批推进）。

### 3.1 `AuthoritySecret` 解析链与零默认密钥原则
- [`crates/fg-gate/src/authority.rs`](../crates/fg-gate/src/authority.rs) 中的 `read_core_authority_secret` **优先**读取 `.taxis/repo.txc` `CONF` 节的 `core.authoritysecret`，仅在无原生容器时才回退旧 INI 配置或环境变量；
- 生产路径要求显式 32 字节密钥，**不存在硬编码默认生产密钥**；缺少密钥时闭环拒绝。

### 3.2 `taxis promotion request` 的实测证据门槛
在 [`src/bin/taxis_cmd/promotion.rs`](../src/bin/taxis_cmd/promotion.rs) 中，入口先经 `PolicyFloor::resolve`、`floor.assert_healthy()`、`preset_for_tier(floor.tier)` 与 `floor.assert_permits` 锁定保险箱策略下限；随后 `parse_auto_score` 强制要求候选提交提供可验证证据之一：
1. **Sealed Fractal Audit Tree**（`refs/fractal/audit/...` 中固化的已验签回执，可由内核自审或外部 Ring 1 `taxis audit ingest` 封印）；或
2. **已签名 v1 验证回执文件**（`--receipt .taxis/verify-receipt.json`，遵循 [`quality-evidence.md`](quality-evidence.md) 的 RFC 8785 + SM3 / HMAC-SM3 规范）。

- 仅通过 CLI 传入 `--score`/`--cai`/`--ci-lower` 而缺少上述加密回执时，一律返回 `unverified promotion blocked` 拒收；
- 若 CLI 声明分数高于已验证回执中的分值超过 `0.5`，同样立即拒收。

### 3.3 `taxis promotion approve` 的防重放挑战-响应鉴权
[`crates/fg-topology/src/authorizer.rs`](../crates/fg-topology/src/authorizer.rs) 的 `StandardNonceAuthorizer` 已移除未认证裸 nonce 回退分支，审批必须同时满足：
1. 构造 `StandardNonceAuthorizer::new().with_authority_secret(secret)`（未绑定 `AuthoritySecret` 时闭环失败）；
2. 校验请求 ID、候选 `Oid`、32 字节 `challenge_nonce`（经 `ct_eq_bytes` 恒定时间比对）、1 小时租期窗口、非空人类操作员身份与审批会话令牌；
3. 验证 32 字节 **HMAC-SM3** 标签，签名原像为域分离拼接串：
   ```text
   "taxis-elevation-sm3-v1|"
     || request_id || "|"
     || candidate_commit_oid || "|"
     || challenge_nonce[32] || "|"
     || operator_name || "|"
     || approval_session_token || "|"
     || timestamp_ms_le[8]
   ```

---

## 4. 无工作树分形审计树（`AuditTreeMaterializer`）

[`crates/fg-topology/src/audit_tree/mod.rs`](../crates/fg-topology/src/audit_tree/mod.rs) 提供纯 ODB、无物理工作树的审计证据物化机制：
- **严格命名空间隔离**：仅允许写入 `refs/fractal/audit/{trunk, cell/*/main, cell/*/card/*/main, cell/*/card/*/sub/*}`，对任何非审计引用（`!target_ref.is_audit_tree()`）直接返回 `FractalError::AccessDenied`；
- **Ring 1 外部证据接入（`taxis audit ingest`）**：[`ingest_cmd.rs`](../src/bin/taxis_cmd/audit_cmd/ingest_cmd.rs) 与 [`ingest_seal.rs`](../src/bin/taxis_cmd/audit_cmd/ingest_seal.rs) 接收外部提交的 schema-v1 `AnalysisEvidence` JSON，核对源提交 `tree_oid` 与快照树一致，借助 `bootstrap_scheduler_telemetry` 延续 `previousEvidenceDigest` 链并由 `AuthoritySecret` 签发 `TrustedReviewReceipt` 后写入审计树；
- **层级向上归约**：在子级审计树落盘 `AnalysisEvidence` / `TrustedReviewReceipt` / AAS 摘要后，可向上级审计树写入 `rollups/*.json`（`AuditChildRollupMeta`）记录子级 `child_ref`、`child_commit_oid`、`child_tree_oid` 与 `source_commit_oid`，供常驻守护进程的 `QueryAuditReport` 与晋级门禁直接从 ODB 检索。

---

## 5. 自举晋级演练闭环（`PROMOTION-BRIDGE-05`）

- [`scripts/ps1/audit-taxis.ps1`](../scripts/ps1/audit-taxis.ps1) 与 [`scripts/sh/audit-taxis.sh`](../scripts/sh/audit-taxis.sh) 的 `PROMOTION-BRIDGE-05` 步骤已接入 Sealed Fractal Audit Tree 闭环：先执行 `taxis audit run --sync` 并将审计树固化至 `refs/fractal/audit/trunk`，再携 `--require-audit-tree` 发起 `taxis promotion request` 并通过 `taxis promotion list --json` 校验候选入账与 `.taxis/repo.txc` 落盘，在保持内核鉴权零降级的前提下完成端到端自举验证。
