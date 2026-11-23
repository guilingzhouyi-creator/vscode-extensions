# 10. Taxis 单串行端到端夹具评测规约

> **模块定位**：`fractal-git` 单线程 E2E 夹具对比评测套件 (`src/bench/e2e/`)
> **关联架构规约**：[`ARCHITECTURE.md`](ARCHITECTURE.md) §9、[`docs/README.md`](README.md)
> **底层实现源码**：[`src/bench/e2e/`](../src/bench/e2e/)、[`src/bin/taxis_cmd/bench_e2e.rs`](../src/bin/taxis_cmd/bench_e2e.rs)
> **领域治理规则**：`FGT-COR-001`、`FGT-PRF-001`、`FGT-STO-001`、`FGT-ALG-001`、`TB-REGRESSION`

---

## 1. 评测目的与口径边界（重要澄清）

> **客观测量口径说明**：本套件（`src/bench/e2e/`）使用确定性小规模夹具（`taxis_open_source_workload_v1`，共 **6 个文件 / 23 个 Git 对象 / 58 KB**），在单核串行约束下（`pack.threads=1`、`checkout.workers=1`）对比两种**工作内容不同**的路径：
> - **Git 侧**：启动外部 `git clone` 子进程并执行**完整物理工作树检出**（包含进程创建、Pack 解压与 6 个工作树文件落盘）；
> - **Taxis 侧**：在当前 Rust 进程内直接调用 `InPlaceBundleConsumer` 与 `InMemoryIndexTree` 执行**内存稀疏挂载**（不启动子进程、不在工作区落盘物理文件）。
>
> 因此，下文中的时延倍数（如 `20 ms vs 272 ms`）与 `0 KB` 工作区写入反映的是**「进程内按需内存挂载」与「外部子进程全量物理检出」的机制差异**（且小样本下受 Windows 进程启动开销主导），**不得**解读为 Taxis CLI 同口径全量物理检出比 Git 快 13.6 倍。
> 如需参考同为真实 CLI 进程的原生大规模操作耗时，请参阅 [`docs/README.md`](README.md) 中的 **5,000 文件纯原生 `.taxis/` CLI 实测数据**。

---

## 2. 评测流水线五阶段结构

评测引擎由 [`src/bench/e2e/runner.rs`](../src/bench/e2e/runner.rs) 与 [`src/bench/e2e/phases.rs`](../src/bench/e2e/phases.rs) 驱动，每轮迭代依次执行：

```mermaid
flowchart TD
  START(["确定性 Git Bundle 夹具 (6 文件 / 23 对象 / 58 KB)"]) --> P1
  
  subgraph P1["阶段一：外部 git clone 物理检出 vs. 进程内 Taxis 内存挂载"]
    GIT_CLONE["外部子进程 git clone (pack.threads=1)<br/>全量解压并落盘 6 个工作树文件"]
    TAXIS_PROJ["进程内 InPlaceBundleConsumer + InMemoryIndexTree<br/>仅摄入 ODB 并挂载内存稀疏树 (0 工作树落盘)"]
  end
  
  P1 --> P2
  
  subgraph P2["阶段二：首字节读取 (TTFB) 与逐字节等价校验"]
    GIT_READ["Git 工作区物理文件读取"]
    TAXIS_READ["Taxis 稀疏索引定位 + ODB 按需读出"]
    PARITY_ASSERT{"逐字节载荷断言<br/>git_bytes == taxis_payload"}
  end
  
  P2 --> P3
  
  subgraph P3["阶段三：局部修改与 FastCDC 边界愈合"]
    EDIT_INJECT["注入局部修改 (中间改写 + 末尾追加)"]
    FASTCDC_APPLY["FastCDC apply_edits 局部重分块"]
    REUSE_CALC["计算未改分块复用率"]
  end
  
  P3 --> P4
  
  subgraph P4["阶段四：持久化写入测量"]
    GIT_COMMIT["Git 侧单文件提交模拟 (落盘 + fsync)"]
    TAXIS_WAL["Taxis WalJournal (TAXW 帧) 同步追加"]
    TAXIS_ODB["LooseOdb 对象写入 (.taxis/objects)"]
  end
  
  P4 --> P5
  
  subgraph P5["阶段五：进程峰值常驻内存 (Peak RSS) 与棘轮校验"]
    RSS_QUERY["查询当前进程 Peak RSS"]
    RATCHET_CMP["对照基线检查 TB-REGRESSION"]
  end
```

---

## 3. 五阶段测量细节

1. **阶段一（工作区就绪）**：Git 侧计入子进程启动到退出的墙钟时间并统计工作树落盘字节；Taxis 侧进程内解析 Bundle 到 ODB 并挂载内存稀疏树，工作树落盘为 0。
2. **阶段二（TTFB 与字节等价性）**：在阶段一基础上累加读取目标文件载荷的耗时，并强制断言 `git_file_bytes == blob_obj.payload`（任何单字节差异立即失败）。
3. **阶段三（FastCDC `apply_edits`）**：基于 64 位 Gear Hash（最小 512B、平均 2KB、最大 8KB），仅对受编辑波及的边缘窗口重分块，统计未变分块的复用比例：
   $$\text{ReuseRatio} = \frac{\sum_{c \in \text{NewChunks}} \mathbb{I}(c.\text{oid} \in \text{OriginalChunks})}{|\text{NewChunks}|} \times 100\%$$
4. **阶段四（WAL 与 ODB 写入）**：测量 `WalJournal`（`TAXW` 帧）同步落盘耗时与后续 `LooseOdb` 对象写入耗时（注：早期文档中的 `CasBackend::put_block` 已移除，当前实现见 `src/bench/e2e/phases.rs` 中的 `LooseOdb`）。
5. **阶段五（Peak RSS）**：Windows 通过 `K32GetProcessMemoryInfo` 查询 `PeakWorkingSetSize`，Linux 解析 `/proc/self/status`。

---

## 4. 冻结夹具参考数据（Windows NTFS, Release, 6 文件 / 58 KB 夹具）

> 下表为 `baselines/taxis-e2e.release.baseline.json` 在 Windows 单核小夹具上的参考记录，仅反映上述特定口径与规模：

| 度量维度 | Git 外部子进程全量检出 | Taxis 进程内内存挂载 | 备注 |
| :--- | :--- | :--- | :--- |
| **就绪耗时** | `272 ms` | `20 ms` | Git 侧包含外部进程启动 + 全量工作树写盘 |
| **工作树物理文件 / 写入字节** | `6` 文件 / `58 KB` | `0` 文件 / `0 KB` | Taxis 侧不物化物理工作树，仅摄入 ODB |
| **目标文件首字节读取 (含就绪)** | `281,930 µs` | `20,677 µs` | 强制逐字节等价断言通过 |
| **FastCDC 局部修改分块复用率** | `0.0%`（整文件重哈希） | `81.8%`（`13 µs` 重分块） | 仅针对目标文本的局部改写样本 |
| **持久化写入耗时** | `8,041 µs`（Git 完整提交） | `2,998 µs`（WAL）+ `2,720 µs`（`LooseOdb`） | 两阶段拆分写入 |
| **当前进程 Peak RSS** | — | `6.45 MB` | 测试进程峰值常驻内存 |

---

## 5. 模块组织

```text
fractal-git/src/bench/e2e/
├── options.rs        // 参数配置 (E2eBenchmarkOptions) 与跨平台 Peak RSS 查询
├── phases.rs         // 五阶段核心执行逻辑 (clone/projection/ttfb/fastcdc/wal+LooseOdb)
├── projection.rs     // 隔离目录分配、树查找与 ScopeProjection 稀疏索引解析
├── report.rs         // 报告结构 (E2eBenchmarkReport)、表格渲染与 TB-REGRESSION 比对
├── workload.rs       // 6 文件 / 23 对象确定性 Git Bundle 夹具构造
├── runner.rs         // 流水线协调器 (E2eBenchmarkRunner)
└── mod.rs            // 门面与不变式校验
```

---

## 6. 复现命令

```powershell
# 运行 E2E 集成与对抗测试
cargo test --manifest-path fractal-git/Cargo.toml --test test_e2e_clone_benchmark
cargo test --manifest-path fractal-git/Cargo.toml --test test_adversarial_projection --test test_adversarial_durability

# 运行 19 项内核微基准并校验基线
cargo run --release --manifest-path fractal-git/Cargo.toml --bin taxis -- bench -m 5 --verify-baseline auto
```
