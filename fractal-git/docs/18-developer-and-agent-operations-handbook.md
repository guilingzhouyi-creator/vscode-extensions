# 18. Taxis 开发者与 AI Agent 实战运维手册

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`src/bin/taxis.rs`](../src/bin/taxis.rs)、[`src/bin/taxis_cmd/init.rs`](../src/bin/taxis_cmd/init.rs)、[`src/bin/taxis_cmd/status.rs`](../src/bin/taxis_cmd/status.rs)、[`src/bin/taxis_cmd/policy/mod.rs`](../src/bin/taxis_cmd/policy/mod.rs)、[`src/bin/taxis_cmd/policy/hook_parse.rs`](../src/bin/taxis_cmd/policy/hook_parse.rs)、[`src/bin/taxis_cmd/operation.rs`](../src/bin/taxis_cmd/operation.rs)、[`src/bin/taxis_cmd/diagnostics_tool.rs`](../src/bin/taxis_cmd/diagnostics_tool.rs)、[`src/bin/taxis_cmd/daemon_fsmonitor.rs`](../src/bin/taxis_cmd/daemon_fsmonitor.rs)、[`src/bin/taxis_cmd/quarantine.rs`](../src/bin/taxis_cmd/quarantine.rs)、[`src/bin/taxis_cmd/undo.rs`](../src/bin/taxis_cmd/undo.rs)
> **关联规约**：[`11-taxc-native-container-and-repo-layout.md`](11-taxc-native-container-and-repo-layout.md)、[`12-cli-command-surface-daemon-ipc-and-protocols.md`](12-cli-command-surface-daemon-ipc-and-protocols.md)、[`13-policy-vault-authority-and-promotion-security-model.md`](13-policy-vault-authority-and-promotion-security-model.md)、[`15-generalized-taxonomy-hooks-and-loose-object-model.md`](15-generalized-taxonomy-hooks-and-loose-object-model.md)、[`16-large-tree-worktree-engine-and-fsmonitor.md`](16-large-tree-worktree-engine-and-fsmonitor.md)、[`17-dag-revset-sieve-cache-and-distribution-guide.md`](17-dag-revset-sieve-cache-and-distribution-guide.md)

---

## 1. 快速上手：两种仓库模式选型（`Normal` vs `Strict`）

Taxis 在 `taxis init` 初始化时将不可变的 `RepoMode` 写入 `.taxis/repo.txc` 的 `META` 节中。**仓库模式一经创建永久不可切换**（`taxis config` 修改 `core.repomode` 或 `taxis.mode` 会被闭环拒收）。请根据团队工作流在建仓时一次选定。

### 1.1 `RepoMode::Normal` 与 `RepoMode::Strict` 对比

| 维度 | `RepoMode::Normal`（Git 等价模式） | `RepoMode::Strict`（全栈治理模式，默认） |
| :--- | :--- | :--- |
| **初始化命令** | `taxis init --mode normal`（简写 `--normal` / `--standard`） | `taxis init` 或 `taxis init --mode strict`（或 `--strict`） |
| **默认布局与容器** | `.taxis/repo.txc`（TAXC v2）+ `.taxis/objects/`，零 `.git/` 哨兵 | 同左；额外默认密封 `.taxis/.taxis-policy.{txp,seal}` |
| **分支与提交门禁** | 默认均为 `native`（允许任意分支名与常规提交信息） | 默认提交 `strict`（可按 `--branch-policy` / `--commit-policy` 定制） |
| **策略保险箱（TXPF v4）** | 默认不强制创建；支持通过 `taxis policy init` **按需启用（opt-in）** | 强制存在并由 `taxis doctor` 校验 `HMAC-SM3` 完整性 |
| **StrictOnly 子命令** | **闭环拒绝**（`blackboard`、`vfs`、`checkpoint`、`seed`、`promotion`、`audit`、`quarantine`、`verify`、`gate-slice`、`authority`、`reclaim`、`operation`、`undo`、`daemon`、`preflight`、`project`、`quality`、`changed`、`unarchive`、`worktree reslice`） | **全量开放**（五层分形、多 Agent 协同、零落盘 VFS 与主干晋级） |
| **典型适用场景** | 个人开发者、传统单分支/常规分支协作项目、追求纯速度的 Git 替代工作流 | 多 AI Agent 并发开发、大型分形工作树隔离、强审计与人机提权主干治理工程 |

> **布局模式补充**：两种仓库模式均支持 `--dev`（默认，`.taxis/` 直接位于工作区根目录）与 `--release`（全局 CAS 存储区 + 目录联接/符号链接）。在 `Normal` 模式下传入 `--lock-policy`、`--authority-secret`、`--branch-policy strict|advisory` 或 `--commit-policy strict|conventional` 将被 `taxis init` 直接拒绝。

### 1.2 仓库初始化、体检、状态与差异高频指令

```bash
# 1. 初始化仓库
# 1a. Git 等价模式（无门禁仪式，支持 --dev 或 --release）
taxis init --mode normal --dev --conflict-mode git-compat

# 1b. 全栈 Strict 模式（默认，绑定开发/生产布局与人类提权秘钥）
taxis init --mode strict --branch-policy strict --commit-policy strict
# 或显式传入 64 位 Hex 秘钥并锁定保险箱：
taxis init --strict --lock-policy --authority-secret <64-hex-secret>

# 2. 全量健康体检（支持 --json 机器输出与 --workspace <dir>）
taxis doctor
taxis doctor --workspace path/to/repo --json

# 3. 4 级高速状态检查（默认 -unormal，可按路径过滤或关闭未跟踪扫描）
taxis status                    # 等价 -unormal，折叠纯未跟踪目录
taxis status -uno               # 跳过未跟踪文件扫描（大仓最快）
taxis status -uall              # 展开列出所有未忽略的未跟踪文件
taxis status --porcelain=v2 -b  # 机器可读 Porcelain v2 + 分支头
taxis status -- src/ crates/fg-core/

# 4. 差异对比
taxis diff                      # 工作区 vs 索引（未暂存变更）
taxis diff --cached             # 索引 vs HEAD（已暂存变更，等价 --staged）
taxis diff --stat HEAD~1 HEAD   # 两个版本间变更统计
taxis diff --format ast-summary -- src/lib.rs
taxis diff --scope crates/fg-gate/ -- src/
```

---

## 2. 项目治理定制手册（`taxis policy`）

所有策略全部以二进制加密格式存储于 `<common_dir>/.taxis-policy.txp`（严格 **TXPF v4**，`POLICY_PAYLOAD_SCHEMA_VERSION = 4`）及伴随封印 `.taxis-policy.seal`（与 `repo.txc` `META.repo_id` 恒定时间绑定），**`.taxis/` 内严禁任何 JSON 策略清单**。

> **鉴权凭证说明**：执行 `taxis policy show`、保险箱策略降级、`lock`/`unlock`/`reset`、放宽卫生/后缀规则以及所有 `hook add/enable/disable/remove` 变更时，必须通过环境变量 `TAXIS_AUTHORITY_SECRET`（64 位 Hex）、`TAXIS_AUTHORITY_TOKEN` 或参数 `--token <credential>` 提供人类权威凭证。可用 `taxis authority issue --subject <name> [--ttl 3600]` 签发短期令牌。

### 2.1 初始化与检视 TXPF v4 保险箱（含 `Normal` 模式 Opt-In）

即使仓库以 `taxis init --mode normal` 创建，开发者仍可按需初始化策略保险箱，以享用双轨文件分类、16 阶段自定义钩子与结构化日志 GC（不强加分形分支命名约束）：

```bash
# 在 Normal 模式仓库按需开启 TXPF v4 保险箱（保持分支与提交为 native）
taxis policy init --branch-tier native --commit-tier native

# 在 Strict 模式仓库初始化或带锁密封保险箱
taxis policy init --branch-tier strict --commit-tier strict --lock

# 查看保险箱健康状态（无需秘钥；返回值 health: verified | missing_after_init | tampered_or_corrupt | uninitialized_external）
taxis policy status --json

# 解密并打印完整 TXPF v4 策略载荷（需要 AuthoritySecret / --token）
taxis policy show --json

# 校验分支名是否符合当前保险箱 5 层分形文法（5 段规范卡或 3 段门面分支）
taxis policy check cell/fractal-git/card/card-01/main
taxis policy check feat/fractal-git/card-01

# 登记新域 Cell、锁定/解锁策略、调整分支与提交下限
taxis policy add-cell runtime-engine
taxis policy lock
taxis policy unlock
taxis policy set-branch-tier advisory
taxis policy set-commit-tier conventional
```

### 2.2 切换 `HygieneProfile` 与 16 位能力掩码

[`HygieneProfile`](../crates/fg-core/src/models/hygiene_profile.rs) 将代码卫生检查与分支/提交层级解耦，支持四档命名基线（`minimal`、`relaxed`、`standard`、`strict`）与 10 个细粒度能力开关（通过 `--enable` / `--disable` 逗号分隔列表叠加）：

- 可用能力标志：`conflict-markers`、`secret-scan`、`eloc-bounds`、`density-guard`、`ast-deep`、`trampoline-guard`、`loop-alloc-guard`、`strict-unknown-ext`、`strict-no-js`、`admission-floor`。

```bash
# 查看当前生效的卫生档位与能力位
taxis policy hygiene show --json

# 场景 A：通用生产后端/多语言工程（允许未知后缀与 .js，保留冲突/密钥/ELOC/AST）
taxis policy hygiene set standard

# 场景 B：严格内核仓，但在特定阶段临时放宽单一检查位（需人类权威凭证）
taxis policy hygiene set strict --disable loop-alloc-guard,trampoline-guard

# 场景 C：在 relaxed 基线上额外开启 AST 审计与未知后缀拦截
taxis policy hygiene set relaxed --enable ast-deep,strict-unknown-ext
```

### 2.3 注册双轨文件分类规则（`taxis policy ext`）

[`FileTaxonomyPolicy`](../crates/fg-core/src/models/file_taxonomy/mod.rs) 将**审查通道（`--audit`）**与**工作树投影通道（`--projection`）**彻底正交解耦，支持 4 级匹配键（长度上限 48 字节）：
1. 精确文件名：`exact:<name>`（如 `exact:BUILD.bazel`）
2. 文件名前缀：`prefix:<stem>`（如 `prefix:.env.`，按最长前缀匹配）
3. 复合扩展名：如 `.d.ts`、`.pb.go`
4. 单扩展名：如 `.proto`、`.wgsl`、`.shader`

可选参数（Verified from `src/bin/taxis_cmd/policy/ext_actions.rs`）：
- 必填：`--kind <source|doc|invalid>`
- 通道与方言：`--audit <exempt|binary|secret|eloc|ast>`、`--projection <excluded|virtual|shared-ro|writable>`、`--dialect <none|rust|ts|py|gd|sh|ps1|go|text|config>`
- 精细配额开关：`--new-ceiling <f64>`、`--existing-ceiling <f64>`、`--refactor-ceiling <f64>`、`--del-ceiling <f64>`、`--add-floor <f64>`、`--weight-bps <u16>`、`--batch-weight-bps <u16>`、`--max-bytes <u64>`、`--ast-audit <bool>`、`--density <bool>`、`--allow-strict <bool>`、`--allow-projection <bool>`、`--exempt-min <bool>`

```bash
# 1. 将 .proto 设为共享只读投影（不占 Agent 可写配额）+ 密钥/配置审查
taxis policy ext set .proto --kind source --audit secret --projection shared-ro --dialect config

# 2. 将 TypeScript 声明文件 .d.ts 设为共享只读 + AST 审查
taxis policy ext set .d.ts --kind source --audit ast --projection shared-ro --dialect ts

# 3. 将构建文件精确名 BUILD.bazel 设为仅虚拟投影（不物化到 Agent 磁盘）
taxis policy ext set exact:BUILD.bazel --kind doc --projection virtual

# 4. 将敏感环境文件前缀 prefix:.env. 彻底排除出 Agent 投影并强制密钥扫描
taxis policy ext set prefix:.env. --kind invalid --audit secret --projection excluded

# 5. 检查特定路径解析出的最终双轨策略，或列出/删除覆盖规则
taxis policy ext inspect api/order.proto --json
taxis policy ext list
taxis policy ext strict-unknown false
taxis policy ext remove .proto
taxis policy ext reset
```

### 2.4 注册声明式与 SM3 钉扎受限自定义钩子（`taxis policy hook`）

所有自定义钩子均由人类权威写入 `.taxis-policy.txp`（**永不读取 `.taxis/hooks/` 目录**），并在 `HookPipeline` 第 2 层按 `(priority, id)` 升序调度。

#### 支持的 16 个生命周期阶段（`--phase`）
- **阻断阶段（Blocking，默认开启防篡改封印）**：`pre-stage`、`pre-commit`、`commit-msg`、`pre-worktree-project`、`pre-checkout`、`pre-merge`、`on-conflict`、`pre-rebase`、`pre-ref-update`、`pre-checkpoint-promote`、`pre-promotion`、`pre-exchange`。
- **遥测阶段（Advisory，仅告警不阻断）**：`post-stage`、`post-commit`、`post-worktree-project`、`post-merge`。

#### 两种安全运行时配方（Verified from `hook_actions.rs` & `hook_parse.rs`）

1. **进程内声明式规则（`--rule`，零子进程开销）**
   支持规则类型：`forbid-path-prefix`、`forbid-path-suffix`、`forbid-content`、`require-trailer`、`max-file-bytes`。

```bash
# 禁止暂存任何位于 secrets/ 前缀下的文件（不可通过 --no-verify 跳过）
taxis policy hook add \
  --id block-secrets-dir \
  --phase pre-stage \
  --rule forbid-path-prefix \
  --pattern secrets/ \
  --mode fail-closed \
  --no-skip

# 禁止在可写源码中提交调试关键字，仅告警
taxis policy hook add \
  --id warn-debug-marker \
  --phase pre-commit \
  --rule forbid-content \
  --pattern "DO_NOT_SUBMIT" \
  --projection writable \
  --mode advisory-warn

# 限制单文件最大体积为 512 KiB
taxis policy hook add \
  --id cap-asset-bytes \
  --phase pre-stage \
  --rule max-file-bytes \
  --limit 524288 \
  --ext .wgsl,.proto
```

2. **SM3 钉扎受限子进程（`--program` + `--pin-file`）**
   内核强制执行 6 重沙箱：零 shell 展开、`--pin-file` 前后双检 SM3、`env_clear()` 剥离凭据（仅放行显式 `--env` 键）、只读 `stdin` JSON（`taxis-hook-input/v1`）、进程树强杀（`--timeout-ms` 限定 `50..=30000`）与阻断阶段容器/保险箱 SM3 防篡改封印。

```bash
# 注册带 SM3 摘要钉扎的脚本检查器（执行前后校验 scripts/checks/proto_lint.py 的 SM3 指纹）
taxis policy hook add \
  --id proto-lint \
  --phase pre-commit \
  --program python3 \
  --arg scripts/checks/proto_lint.py \
  --pin-file scripts/checks/proto_lint.py \
  --ext .proto \
  --tier any \
  --priority 50 \
  --timeout-ms 5000 \
  --mode quarantine-and-block

# 查看、启停或移除已注册钩子
taxis policy hook list --json
taxis policy hook disable proto-lint
taxis policy hook enable proto-lint
taxis policy hook remove proto-lint
```

> **安全边界提示**：未通过 `--pin-file` 钉扎 SM3 时，内核禁止裸调用 `sh`/`bash`/`cmd`/`pwsh`/`powershell`（触发 `FGT-SEC-HOOK-SHELL`）；即便钉扎后也禁止传入 `-c`/`-e`/`/c`/`/k`/`-command`/`-encodedcommand` 等内联执行标志。

---

## 3. 多 Agent 协作完整工作流（`Strict` 模式端到端）

以下给出两个 Agent（或一名主协调 Agent 与子 Agent）在 `Strict` 仓库中并发协同的标准操作序列，全部标志均经 CLI 解析器核验：

### 第 1 步：在 Intent Blackboard 上申报路径与符号租约

```bash
# 检查目标作用域是否空闲
taxis blackboard check --file crates/fg-gate/src/hook_dispatch.rs --scope crates/fg-gate/ --json

# 抢占带 TTL（默认 300s）的意图租约
taxis blackboard claim \
  --agent sub-agent-01 \
  --file crates/fg-gate/src/hook_dispatch.rs \
  --scope crates/fg-gate/ \
  --symbol evaluate_phase_layered \
  --symbol-kind fn \
  --ttl 600
```

### 第 2 步：分配作用域隔离的链接工作树（`worktree add`）

```bash
# 分配仅投射目标作用域的子工作树，并可挂载环境种子（如预置依赖缓存）
taxis worktree add .worktrees/card-01-sub-01 \
  --cell core \
  --card card-01 \
  --sub sub-01 \
  --scope crates/fg-gate/ \
  --scope tests/ \
  --exclude target/ \
  --mode cow \
  --seed-mount rust-deps:target
```

### 第 3 步：使用零落盘 VFS 叠加层进行高频试错（`taxis vfs`）

在将修改落入物理工作树之前，Agent 可在持久化虚拟叠加层（`--session`）中零磁盘污染地读写、编辑与检索：

```bash
# 从 ODB 基线读取与检索
taxis vfs list crates/fg-gate/ --session s-01
taxis vfs read crates/fg-gate/src/hook_dispatch.rs --session s-01
taxis vfs grep "evaluate_phase_layered" --session s-01

# 在作用域围栏内写入或局部替换（越出 worktree --scope 将被 AUTHORITY_BREACH 拦截）
taxis vfs edit crates/fg-gate/src/hook_dispatch.rs \
  --session s-01 \
  --scope crates/fg-gate/ \
  --find "old_symbol" \
  --replace "new_symbol"

# 查看叠加层差异，确认无误后增量冲刷（Detach-on-Write）到物理工作树
taxis vfs diff --session s-01
taxis vfs flush --session s-01 --worktree .worktrees/card-01-sub-01 --clear
```

### 第 4 步：MCTS 临时检查点分支、回退与门控晋升（`taxis checkpoint`）

```bash
# 保存当前状态或直接从 VFS 会话生成临时检查点（写入 refs/fractal/ephemeral/...）
taxis checkpoint save --id try-a -m "attempt refactor A" --from-vfs s-01
taxis checkpoint fork try-a --to try-b

# 对比两条试错路径差异；若 try-b 不理想可零风险回卷工作树或 VFS 会话
taxis checkpoint diff try-a try-b
taxis checkpoint rewind try-a --worktree .worktrees/card-01-sub-01

# 通过 Ring 0 门禁校验后将最优检查点晋升至受控分支（Strict 档位需按模板填写结构化正文）
taxis checkpoint promote try-a -m "refactor(gate): simplify layered dispatch

[Project] fractal-git
[Why] Reduce branching overhead in layered hook dispatch.
[Changed] Simplified hook_dispatch.rs phase routing.
[Verification] cargo test -p fg-gate"
```

### 第 5 步：执行工作树内暂存提交与无工作树审计封印（`taxis audit`）

```bash
# 暂存、提交并触发内置三层钩子与静态审计
taxis add crates/fg-gate/src/hook_dispatch.rs
taxis commit -m "feat(gate): enforce layered dispatch invariants

[Project] fractal-git
[Why] Keep Layer 0 invariants non-bypassable across custom hook phases.
[Changed] Updated hook_dispatch.rs layered evaluation ordering.
[Verification] cargo test -p fg-gate"

# 触发同步 ODB 审计树物化（不生成 .audit-logs/ 落盘文件；规范 Tier-3 卡片引用需含 /card/）
taxis audit run --sync --ref refs/fractal/cell/core/card/card-01/main

# 或从 Ring 1 外部评审流水线摄入已验证 Schema v1 AnalysisEvidence（需权威凭证）
taxis audit ingest \
  --evidence out/analysis-evidence.json \
  --ref refs/fractal/cell/core/card/card-01/main \
  --token <authority-token>

# 查询审计状态与最新密封报告
taxis audit status --json
taxis audit latest --json
```

### 第 6 步：两阶段主干晋级与物理点击提权（`taxis promotion`）

```bash
# 阶段 1：登记候选提交（必须绑定 Sealed Fractal Audit Tree 或签名回执，严禁裸分自签）
taxis promotion request \
  --candidate <40-hex-commit-oid> \
  --receipt .taxis/verify-receipt.json \
  --agent sub-agent-01 \
  --summary "Promote verified card-01 slice to System Trunk"

# 查看待审批队列
taxis promotion list --json

# 阶段 2：人类操作员确认后携带 64 位 Hex HMAC-SM3 提权签名证明审批推进主干（裸 challenge_nonce 会被闭环拒绝）
taxis promotion approve \
  --id <request-id> \
  --operator "Alice" \
  --email "alice@example.com" \
  --session <gui-approval-session-token> \
  --nonce <64-hex-hmac-sm3-proof> \
  --timestamp-ms <signed-epoch-ms>
```

### 第 7 步：释放租约并回收工作树入温槽位池

```bash
# 释放黑板租约需匹配当前 TAXIS_AGENT_ID、对应子代理 HEAD 分支或人类权威凭证
TAXIS_AGENT_ID=sub-agent-01 taxis blackboard release --agent sub-agent-01
taxis worktree remove --recycle .worktrees/card-01-sub-01
```

---

## 4. 面向 Agent 的结构化操作历史、日志 GC 与 Daemon FSMonitor 运维

### 4.1 紧凑操作历史与异常溯源（`taxis operation`）

[`operation.rs`](../src/bin/taxis_cmd/operation.rs) 与 [`operation_structured.rs`](../src/bin/taxis_cmd/operation_structured.rs) 融合了 `OperationGraph` 快照与 Jujutsu 风格单行结构化日志（每行约 15–25 Tokens），显著节省 Agent 上下文窗口：

```bash
# 查看最近 20 条操作历史（支持别名 taxis op）
taxis operation --limit 20

# 仅输出单行紧凑视图（去除标题头，或使用全局 --json 输出 JSON 数组）
taxis operation --compact --limit 30
taxis operation --json --limit 20

# 仅检索被 ±3 天免疫窗口钉扎的异常与阻断上下文
taxis operation --anomalies --limit 50
```

图符语义：`@` 最新常规操作、`o` 历史常规操作、`!` 异常/安全阻断记录、`+` 异常前后 ±3 天被免疫钉扎的关联上下文、`~` 7–14 天有损折叠压缩日摘要（`.lzc`）。

### 4.2 诊断时间线与分层日志 GC（`taxis diagnostics` & `taxis policy log-gc`）

```bash
# 查看结构化时间线 / 免疫异常列表 / 当前日志保留策略
taxis diagnostics timeline --limit 40
taxis diagnostics timeline --anomalies --json
taxis diagnostics anomalies --compact
taxis diagnostics config --json

# 查看当前诊断日志路径与实时尾部（最多 20 行）
taxis diagnostics status
taxis diagnostics path
taxis diagnostics tail

# 模拟演练或强制执行 7d 有损压缩 / 14d 过期回收（始终免疫 diagnostics/anomalies/）
taxis diagnostics gc --dry-run --json
taxis diagnostics gc --force

# 通过 TXPF v4 调整日志保留策略（缩短保留周期需人类权威凭证）
taxis policy log-gc show
taxis policy log-gc set \
  --auto true \
  --anomaly-window-days 3 \
  --lossy-days 7 \
  --expire-days 14 \
  --max-hot-bytes 4194304
```

### 4.3 仓库定期维护与对象清理

```bash
# 一键运行 commit-graph、repack 与 multi-pack-index 构建
taxis maintenance run

# 全量校验所有松散/打包对象 SHA-1 摘要、DAG 连通性与 repo.txc 各节可重编码性
taxis fsck --full --json

# 打包松散对象、触发日志 GC 并清理未引用缓存/温槽位/叠加层/环境种子
taxis gc --prune-cache
taxis gc --auto -q
```

### 4.4 常驻守护进程与 Windows `ReadDirectoryChangesW` OS FSMonitor

启动常驻守护进程后，热索引、`ShardedSieveCache`（小 Blob 64 MiB + 预检树 16 MiB）以及 Windows 上的原生重叠 I/O 目录监控器（`ReadDirectoryChangesW`）将持续驻留内存；CLI `taxis status` 自动通过 `.taxis/daemon.json` 查询 `QueryFsMonitorDirty` 并使用 **50 ms Cookie 同步屏障**实现零滞后增量脏路径扫描：

```bash
# 启动常驻守护进程（同时激活后台异步审计调度器与 OS FSMonitor）
taxis daemon start

# 可选限定监听地址、最大请求数或生命周期
taxis daemon start --addr 127.0.0.1:0 --max-requests 1000 --max-lifetime-ms 3600000

# 无参数执行内存态 IPC + Smart Protocol v2 + SIEVE 缓存自检探针
taxis daemon --json

# 单次 JSON 请求或标准输入二进制帧处理
taxis daemon --request '{"type":"Ping","payload":{"timestamp_ms":1700000000000}}'
taxis daemon --once < ipc-frame.bin

# 优雅停止守护进程（写入 .taxis/daemon.stop 并通过 Condvar 立即唤醒退出）
taxis daemon stop
```

---

## 5. 故障排查与恢复手册（Playbook）

| 故障状态 / 错误码 | 根本原因 | 核验命令与恢复动作 |
| :--- | :--- | :--- |
| **`MissingAfterInit`** | 仓库存在 `.taxis/repo.txc` 或 `.taxis-policy.seal`，但 `.taxis-policy.txp` 被删除（严禁静默降级）。 | 核验 `taxis policy status`；携 `TAXIS_AUTHORITY_SECRET` 执行 `taxis policy init --branch-tier <tier> --commit-tier <tier>` 重建并重新密封保险箱。 |
| **`TamperedOrCorrupt`** | `.taxis-policy.txp` 或 `.seal` 魔数异常、非 TXPF v4 版本、截断、`HMAC-SM3` 验签失败或 `repo_id` 与 `repo.txc` 失配。 | 切勿覆盖取证前日志；先查 `taxis doctor` 与 `taxis diagnostics anomalies`；确认安全后还原已签备份或携 `AuthoritySecret` 执行 `taxis policy init` 重封。 |
| **`FGT-SEC-HOOK-TAMPER`** | 已启用 `--pin-file` 的受限自定义钩子目标在运行前或运行后 1 字节被篡改（或配置了 `pinned_path` 却缺少 `pinned_sm3`），已强制阻断并写入异常免疫分区。 | 运行 `taxis diagnostics anomalies --limit 20` 定位被篡改文件路径；还原文件至可信版本，或携 `AuthoritySecret` 运行 `taxis policy hook add --id <id> ... --pin-file <path>` 重新钉扎 SM3。 |
| **`FGT-SEC-HOOK-MUTATION`** | 自定义钩子在阻断阶段运行期间越权修改了 `.taxis/repo.txc`、`HEAD`、`.taxis-policy.{txp,seal}` 或 `anomalies/`。 | 运行 `taxis diagnostics anomalies` 查明越权钩子 ID，立即执行 `taxis policy hook disable <hook-id>`（或 `remove <hook-id>`），并运行 `taxis doctor` 与 `taxis fsck --full` 验证容器与对象健康。 |
| **`FGT-SEC-HOOK-SHELL` / `FGT-HOOK-TIMEOUT`** | 试图未钉扎直接调用 `sh`/`bash`/`cmd`/`pwsh`，或带内联脚本参数，或子进程超过 `--timeout-ms`（上限 30,000 ms）被进程树强杀。 | 改用声明式 `--rule`；若确需脚本执行，须显式指定 `--program` + `--pin-file` 钉扎脚本且移除 `-c`/`/c` 等内联参数，并将 `--timeout-ms` 调至合理区间（`50..=30000`）。 |
| **`worktree.txw` 状态侧车缓存异常或需强制刷新** | `worktree.txw`（`TXWC` v2）通过 `INDX` 32B SM3 指纹自动校验并在漂移/守护进程重启后 fail-closed 失效；极端外部文件系统时间戳异常时可手动重置。 | 删除主仓 `.taxis/cache/worktree.txw`（或链接工作树 `.taxis/projections/<wt_id>/cache/worktree.txw`），随后重新执行 `taxis status` 自动重建；需要连同清理温槽与物化池时运行 `taxis gc --prune-cache`。 |
| **变更被弹性格离至检疫区（Quarantine）** | 越权或违规修改被安全拦截并隔离于 `.taxis/quarantine/`。 | 执行 `taxis quarantine list --all` 查看隔离 ID，用 `taxis quarantine show <id>` 审查统一补丁；确认合法后用 `taxis quarantine restore <id>` 恢复，或用 `taxis quarantine discard <id>` 丢弃。 |
| **误操作需要回滚分支/索引/工作区** | 误执行 `commit`、`reset`、`merge`、`checkout` 或 `branch` 等历史变更操作。 | 运行 `taxis operation --limit 10` 查看 `OperationGraph` 最近节点，随后执行 `taxis undo` 原子回滚引用、`HEAD`、`INDX` 与工作区文件至前一操作快照。 |
| **`taxis doctor` 报告 `OrphanedLink` / `.git` 哨兵 / 隐藏属性失败** | `--release` 模式工作区链接指向的全局存储区丢失、外部工具误在 `.taxis/` 内生成 `.git` 标记，或目录隐藏属性被清除。 | 执行 `taxis doctor --json` 获取全部失败项；清理 `.taxis/` 内非法 `.git` 哨兵，修复损坏链接或用 `taxis relocate` 重建存储映射，再复跑 `taxis doctor` 确认全绿。 |
