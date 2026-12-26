# Fractal Git 测试工程化体系与基准规范

> **所属模块**：`fractal-git/tests/`
> **核心使命**：提供跨栈确定性测试套件，杜绝孤儿与恒真断言用例，看守 Git 二进制数据协议对等性、原生 `.taxis/` 布局不变量、并发安全与性能回归基线。

---

## 深度测试套件矩阵（1,572 项 Rust 确定性测试 + 83 项 TypeScript 回归与差分测试 = 1,655 项，含 110 个 Rust 测试/支撑文件与 8 个 TS 测试文件）

| 领域分类 | 代表测试套件文件 | 覆盖的核心机制与断言重点 |
| :--- | :--- | :--- |
| **底层对象与协议序列化** | `test_object_codec.rs`<br>`test_tag_codec.rs`<br>`test_pack_generation.rs`<br>`test_multihash_and_transport.rs` | Git Blob/Tree/Commit/Tag 规范二进制序列化、多哈希 OID、Packfile v2 生成与 delta 压缩往返、Smart Protocol v2 `pkt-line` |
| **算法与图遍历** | `test_algorithms.rs`<br>`test_algebraic_conflicts.rs`<br>`test_commit_graph.rs`<br>`test_commit_graph_ancestry.rs`<br>`test_benchmarks.rs` | FastCDC 变长分块与 `apply_edits`、3-Way Merge、偏序集冲突化简、CommitGraph (`CGPH`) 祖先查询、TB-REGRESSION 微基准棘轮 |
| **存储底座与原位引擎** | `test_storage.rs`<br>`test_in_place_engine.rs`<br>`test_commit_materializer.rs`<br>`test_adversarial_durability.rs` | `LooseOdb`、`PackWindowReader`、WAL 截断尾崩溃恢复、TAXC v2 容器报头校验、TIPSE 逆向截断/打洞/SpacePlan/低磁盘微包重打包 |
| **原生布局、工作树隔离与生命周期** | `test_native_purification_invariants.rs`<br>`test_linked_worktree_isolation.rs`<br>`test_worktree_lifecycle.rs`<br>`test_fractal_projection_and_taxonomy.rs`<br>`test_bounded_worktree.rs`<br>`test_index.rs` / `test_in_memory_index.rs` | 原生 `.taxis/` 零 Git 布局产物与 14 个退役命令拒绝、`projections/<wt_id>/` 私有 `HEAD`/`index.txi`/`workflow.txw` 隔离、`worktree lock/unlock/remove/prune` 与 Windows 只读安全清理、`WKTR` v2 锁与配额税则、TAXC `INDX` 往返 |
| **Git 数据协议对等与差分** | `test_git_differential.rs`<br>`test_hosted_git_parity.rs`<br>`test_cli_contract_parity.rs`<br>`test_offline_workflow_parity.rs`<br>`test_plumbing_parity.rs`<br>`test_switch_parity.rs`<br>`test_config_parity.rs`<br>`test_submodules.rs` | 系统 Git baseline 57 项对象向量逐字节差分、原生 `.taxis` 克隆与系统 Git 行为对拍、配置/瓷器/管道命令退出码与子模块路径防护 |
| **治理生命周期、内核硬化与安全鉴权** | `test_kernel_review_hardening.rs`<br>`test_build_changed_and_verify_exec.rs`<br>`test_kernel_policy_vault.rs`<br>`test_kernel_head_penetration.rs`<br>`test_kernel_cascade_migrate.rs`<br>`test_kernel_lineage_reclaim.rs`<br>`test_kernel_strict_bypasses.rs`<br>`test_governance.rs` / `test_governance_pipeline.rs` | 零 TOCTOU `staged_blobs` 拦截、`verify --exec` 进程树超时终止、Ring 1 `taxis audit ingest` 与晋级门禁、`changed --deps`、`.taxis-policy.txp` 保险箱、`HMAC-SM3` 提权鉴权、操作日志与本地 IPC 帧协议 |
| **内核静态检查与质量证据** | `fg-gate` (`verifier`/`canary`/`credit`/`audit_engine`)<br>`fg-topology` (`manifold`/`history_rollup`)<br>`fg-core` (`quality_evidence`/`quality_encoding`) | TKCV 词法引擎拆分、`audit_engine`（Oxc JS/TS、`syn` Rust、`secrets.rs`、`shell_taint.rs`）、IKCE 恒真断言拦截及 `unmeasured` 语义、Jeffreys Beta 信用与 `.taxis/quarantine/` 隔离、RFC 8785 + SM3/HMAC-SM3 向量 |
| **TypeScript 端到端与对等** | `fractal-lifecycle.test.ts`<br>`git-parity.test.ts`<br>`workspace-orchestration.test.ts`<br>`quality-encoding.test.ts`<br>`quality-evidence.test.ts`<br>`binary-git-parity.test.ts`<br>`taxis-native-daemon.test.ts`<br>`tree-renderer.test.ts` | 五层分支文法解析与旧四段卡片拒绝、Pure-TS 对象物化差分、`evaluateBranchVariants` 评估、v1 证据 schema 负向变异、守护进程 IPC 桥与真二进制 `taxis` vs `git` 57 向量差分 |

---

## 验收断言与质量红线
1. **Git 数据协议逐字节对等**：`validate-git-parity.js --require-git --require-taxis` 的 57 项向量必须与系统 `git` 逐字节一致；
2. **原生 `.taxis/` 布局纯净不变量**：`test_native_purification_invariants.rs` 覆盖完整仓库生命周期并断言目录内零 `.git`/`HEAD`/`refs`/`index`/`config`/`hooks`/`logs`/`worktrees` 产物，且所有已退役命令均以非零退出码闭环拒绝；
3. **证据真实性与防刷分**：未提供外部 `MutationRunner` 执行证据时必须显式返回 `unmeasured`，禁止伪造击杀率或将静态扫描冒充为实测通过；
4. **单调性能棘轮（`TB-REGRESSION`）**：19 项微基准须在 `baselines/taxis-perf.<profile>.baseline.json` 的 15% 容差包络内；
5. **零孤儿与零恒真测试**：所有测试用例必须具备明确断言与可复现输入，临时目录统一收口至 `fractal-git/target/test_tmp/` 并由 RAII 守卫清理。
