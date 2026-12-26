---
档号: KALAR-DEV-2026-EV04-003
全宗号: KALAR (卡拉尔世界引擎全宗)
类别号: DEV-EV (技术研发·长期演进归档)
年度: 2026年
案卷号: EV04 (演进_04_全功能MOD工坊与生产级Agent协同伴侣发布体系)
件号: 003
保管期限: 永久 (Permanent)
密级: 内部公开 (Internal Open)
责任者: 卡拉尔世界引擎架构组
题名: 演进_04_全功能MOD工坊与生产级Agent协同伴侣发布体系 —— 阶段3：跨进程IPC守护进程与现场热重载协同机制
形成日期: 2026-10-12
归档日期: 2026-11-21（半夜）
验收状态: 已归档·100%自动化测试验收通过 (PASS)
主题词/关键词: 跨进程IPC守护进程; 现场热重载协同机制
---

# 施工细则：演进 04 全功能MOD工坊与生产级Agent协同伴侣发布体系 —— 阶段3：跨进程IPC守护进程与现场热重载协同机制

> [!NOTE]
> **【施工目标】**：定义当引擎整体工程进度达到 80% 时的生产级跨进程 IPC 伴侣守护进程与现场热重载协同机制。通过本地高性能命名管道或 Localhost Unix Socket / WebSocket，实现正在运行的游戏客户端与外部 AI Agent、VS Code 扩展之间的双向低延迟长程通信。支持创作者在外部保存 MOD JSON 文件时游戏内无感热重载，并支持伴侣 Agent 远程嗅探异常。
> **案卷全局共享上下文**：👉 [KALAR-DEV-2026-EV04-ATT_附件_案卷共享契约与上下文.md](KALAR-DEV-2026-EV04-ATT_附件_案卷共享契约与上下文.md)。
> **【授权依据】**：**已获项目负责人/用户明确授权 (Explicit Authorization)**。
> **对应需求源**：[后端架构需求表索引](../../../后端架构/后端架构需求表索引.md)。
> 📍 **卷内快速直达**：[ATT 共享附件](KALAR-DEV-2026-EV04-ATT_附件_案卷共享契约与上下文.md) ｜ [阶段1](KALAR-DEV-2026-EV04-001_阶段1_生产级独立单文件二进制工作台编译流水线规范.md) ｜ [阶段2](KALAR-DEV-2026-EV04-002_阶段2_全功能创作者工坊前端视图深度接线与交互架构.md) ｜ **阶段3 (当前)** ｜ [阶段4](KALAR-DEV-2026-EV04-004_阶段4_跨平台分发包自动化构建与端到端发布验收矩阵.md)

---

## 📌 第一性原理溯源指针

* **精准上游规范指针**：[AGENTS.md 工作区全局刚性公理](../../../../../AGENTS.md) §二.1、§三、§四.1；[Phase 117 阶段3 细则](../../03_短期施工档案卷/第12期_115到124/Phase_117_黑盒MOD工作台基础骨架与Agent交互试玩伴侣协议施工细则/KALAR-DEV-2026-ST113-003_阶段3_非侵入式伴侣观察总线与现场黑匣子捕获引擎实现.md)
* **核心不变量约束断言**：
  - `Inv-IPC-SECURITY-BOUND-1 (本地安全边界公理)`：跨进程 IPC 严格限制监听在 `127.0.0.1` 本地回环或系统命名管道，严禁对外暴露公共网络端口，防止端口滥用与安全穿透；
  - `Inv-HOT-RELOAD-IDEMPOTENT-2 (热重载幂等洗脱公理)`：触发 MOD 热重载时，必须先原子校验新文件合法性；若存在语法错误保持旧状态运行，若校验通过则执行状态机内存就地置换。
* **防漂移最高指示**：IPC 消息格式必须严格遵从 Phase 117 的观察-行动 Schema，禁止引入不兼容的私有扩展字段。

---

## 一、 跨进程 IPC 守护协同拓扑

```mermaid
flowchart LR
  subgraph ExternalAgent["外部环境 (External Tools & Agents)"]
    IDE["VS Code 扩展 / 文本编辑器"]
    AgentDaemon["外部 AI 伴侣守护进程 (Python / Node / Rust)"]
  end

  subgraph IPCGateway["本地安全 IPC 管道 (Localhost IPC / Pipe)"]
    Pipe["命名管道 (Windows: \\\\.\\pipe\\kalar_companion)\n或 Localhost SSE/WS"]
  end

  subgraph RunningGame["游戏客户端运行实例 (Running Kalar Game)"]
    ObserverBus["CompanionObserverBus (事件流广播)"]
    HotReload["HotReloadCoordinator (文件变更监听与安全热更)"]
  end

  IDE -.->|文件变更写入| HotReload
  ObserverBus -->|非阻塞只读推送| Pipe
  Pipe --> AgentDaemon
```

---

## 二、 施工执行清单 (Milestone 80% 触发)

- [x] Step 3.1: 编写 `backend/infrastructure/companion_ipc_server.gd` 与 `companion_ipc_router.gd` 本地回环 JSON-RPC 服务 (`127.0.0.1`)
- [x] Step 3.2: 编写基于文件修改时间与 SHA-256 指纹的原子热重载调度器 `mod_hot_reload_solver.gd` 与扫描器 `mod_file_watcher_scanner.gd`
- [x] Step 3.3: 编写零依赖 Python 与 Node.js 跨进程伴侣 IPC 客户端 SDK 示例 (`mod_sdk/examples/companion_ipc/`) 并完成与无头 Godot 回环服务联调
