# 13. 策略保险箱、内置钩子管道与晋级鉴权安全模型

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`crates/fg-native/src/policy_vault/`](../crates/fg-native/src/policy_vault/mod.rs)、[`crates/fg-gate/src/policy_floor.rs`](../crates/fg-gate/src/policy_floor.rs)、[`crates/fg-gate/src/authority.rs`](../crates/fg-gate/src/authority.rs)、[`src/bin/taxis_cmd/pipeline_hooks.rs`](../src/bin/taxis_cmd/pipeline_hooks.rs)、[`crates/fg-topology/src/authorizer.rs`](../crates/fg-topology/src/authorizer.rs)、[`crates/fg-topology/src/audit_tree/mod.rs`](../crates/fg-topology/src/audit_tree/mod.rs)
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
| **`Sealed`** | `.taxis-policy.txp` 与 `.taxis-policy.seal` 均存在、`repo_id` 一致且 `HMAC-SM3` 验签通过 | 正常加载策略下限（`EnforcementTier`、`BranchEnforcementTier`） |
| **`MissingAfterInit`** | 仓库已含 `repo.txc` 或 `.taxis-policy.seal`，但 `.taxis-policy.txp` 被删除 | **闭环拒绝**（严禁静默降级为宽松策略），提示经授权执行 `taxis policy init` 重建 |
| **`TamperedOrCorrupt`** | 魔数、长度、`HMAC-SM3` 失败或 `repo_id` 失配 | **闭环拒绝**，返回结构化路径与损坏原因 |
| **`UninitializedExternal`** | 外部裸目录，既无 `repo.txc` 也无 `.taxis-policy.{seal,txp}` | 按未初始化外部目录处理，不隐式伪造 Taxis 保险箱 |

---

## 2. 纯 Rust 内置钩子管道（`pipeline_hooks.rs`）

早期桥接 `.git/hooks/*` 外部 shell 子进程的模块（`crates/fg-gate/src/git_hook/*`、`src/bin/taxis_cmd/git_hooks.rs`）已全部删除。当前提交与原位解压链路统一经 [`src/bin/taxis_cmd/pipeline_hooks.rs`](../src/bin/taxis_cmd/pipeline_hooks.rs) 在进程内调用 `HookPipeline::with_defaults().assert_tier_approved(tier, context)`：
- **消除外部依赖**：不再派生 `sh`/`bash`/`pwsh` 子进程，避免跨平台 shell 差异与外部任意脚本执行面；
- **受保护主干默认沙箱重定向**：在 `Edition::Engineering` 默认策略下，当 `HEAD` 指向受保护主干（如 `refs/heads/main`）且调用方未提供合法人类提权凭证时，`taxis commit` 默认重定向写入沙箱分支 `refs/fractal/cell/cell-default/main` 并发出明确提示，不直接推进 `refs/heads/main`；
- **提交信息结构与禁词守卫**：校验标题规范、`[Project]`、`[Why]`、`[Added]`/`[Changed]`/`[Fixed]`（`fix` 类型提交必须使用 `[Fixed]`）、`[Verification]`（必须引用本次变更实际引入的符号或测试证据，且禁止出现违禁词）。

---

## 3. 主干晋级与 HMAC-SM3 提权鉴权模型

主干晋级拆分为两阶段闭环：`taxis promotion request`（登记候选）与 `taxis promotion approve`（人类签批推进）。

### 3.1 `AuthoritySecret` 解析链与零默认密钥原则
- [`crates/fg-gate/src/authority.rs`](../crates/fg-gate/src/authority.rs) 中的 `read_core_authority_secret` **优先**读取 `.taxis/repo.txc` `CONF` 节的 `core.authoritysecret`，仅在无原生容器时才回退旧 INI 配置或环境变量；
- 生产路径要求显式 32 字节密钥，**不存在硬编码默认生产密钥**；缺少密钥时闭环拒绝。

### 3.2 `taxis promotion request` 的实测证据门槛
在 [`src/bin/taxis_cmd/promotion.rs`](../src/bin/taxis_cmd/promotion.rs) 中，`parse_auto_score` 强制要求候选提交提供可验证证据之一：
1. **Sealed Fractal Audit Tree**（`refs/fractal/audit/...` 中固化的已验签回执）；或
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
- **层级向上归约**：在子级审计树落盘 `AnalysisEvidence` / `TrustedReviewReceipt` / AAS 摘要后，可向上级审计树写入 `rollups/*.json`（`AuditChildRollupMeta`）记录子级 `child_ref`、`child_commit_oid`、`child_tree_oid` 与 `source_commit_oid`，供常驻守护进程的 `QueryAuditReport` 与晋级门禁直接从 ODB 检索。

---

## 5. 已知工程待办（透明记录）

- **`audit-taxis.{ps1,sh}` 第 5 级自举演练脚本同步**：自提交 `7744a295` 强制要求 `taxis promotion request` 携带已签名 `--receipt` 或 Sealed Audit Tree 以来，[`scripts/ps1/audit-taxis.ps1`](../scripts/ps1/audit-taxis.ps1) 与 [`scripts/sh/audit-taxis.sh`](../scripts/sh/audit-taxis.sh) 的 `PROMOTION-BRIDGE-05` 步骤仍以无 `--receipt` 参数发起演练调用，导致该步骤被上述安全门控正常阻断。该现象属于门禁生效与演练脚本滞后，后续应更新演练脚本签发测试回执，而不得削弱内核晋级验签。
