# 施工细则：演进 05 四阶渐进表现适配与可插拔混合渲染桥架构 —— 阶段3：混合渲染桥零拷贝ABI与伴侣协议协同接入

> [!NOTE]
> **【施工目标】** 构建基于共享环形缓冲区与只读内存视图的 `HybridRenderBridge` 可插拔渲染桥 ABI，使 Godot 原生表现壳与外部独立渲染后端（或轻量化浏览器端渲染器）可以在不侵入 `SimCore` 源码的前提下按需接管高负载绘制。
> **【授权依据】**：**已获项目负责人/用户明确授权 (Explicit Authorization)**，准予在 `02_长期演进区` 正式立项构建。
> **对应需求源**：混合引擎架构演进与长远向独立特化渲染管线平滑过渡的底层基础设施需求，兼顾单机安全与生态可扩展性。

---

## 📌 第一性原理溯源指针
* **内存所有权清晰边界**：桥接层仅传递按版本戳对齐的只读快照视图，所有持久性状态所有权仍归 `SimCore`；任何外部渲染后端崩溃或超时不得反向污染模拟核内存（对齐 `ADV-CAN-001` 故障降级隔离）。
* **协议版本号双向握手**：`HybridRenderBridge` 启动时通过 `bridge_abi_version` 与能力掩码握手；一旦外部扩展未实现当前所需特性集，自动无缝回落至 Godot 内置 Stage 3/4 渲染适配器。

---

## 🔌 一、 混合渲染桥通信与降级序列

```mermaid
sequenceDiagram
    participant Sim as "SimCore (固定 Logic Tick)"
    participant Ring as "SnapshotRingBuffer (双缓冲定长槽)"
    participant Ext as "ExternalRenderBackend (可插拔外部后端)"
    participant Fallback as "GodotFallbackAdapter (内置兜底表现)"

    Sim->>Ring: 写入帧版本 Stamp + 增量切片
    alt 外部后端握手成功且心跳健康
        Ring-->>Ext: 只读内存视图映射 / 零拷贝读取
        Ext->>Ext: GPU 实例化绘制与后期合成
    else 外部后端超时或能力不匹配
        Ring-->>Fallback: 自动旁路切换到本地渲染器
        Fallback->>Fallback: 维持连续可玩画面并上报退化事件
    end
```

### 1.1 ABI 数据块内存对齐约定
1. **头部定长元数据（64 字节对齐）**：包含 `abi_major`、`abi_minor`、`logic_tick`、`world_seed`、`snapshot_crc32` 与 `slice_count`。
2. **连续变换数组（Transform SOA Buffer）**：`pos_x`, `pos_y`, `pos_z`, `yaw_packed`, `state_flags` 分通道紧凑排布，便于原生侧或外部 SIMD / Compute Shader 直接消费。
3. **只读命令回传校验口**：外部表现后端只允许回传镜头坐标提示与用户局部交互选框，不得构造伪造伤害或资源增减数据包。

---

## 🤝 二、 与演进 04 伴侣护栏协议协同接入

| 协同接入点 | 传输通道 | 职责约束 | 安全防线 |
| :--- | :--- | :--- | :--- |
| **本地编辑期实时热替换** | 复用伴侣 IPC 心跳与配置重载事件 | 允许开发者在运行态切换表现适配器模板并观察帧率与内存占用变化 | 修改仅作用于视觉包层，禁止篡改当前世界演进种子状态 |
| **MOD 视觉外观挂接** | `.kmod` 视觉覆盖清单校验后注入 `attach_world` | 允许创作者注入风格化着色器包与模型代理表 | 严格隔离着色器复杂度预算，禁止自定义算子执行脚本回调 (`ADV-MOD-001`) |

---

## 📋 三、 阶段验收门禁清单

- [ ] **ABI 握手与 CRC32 校验闭环**：故意注入版本错配或槽位截断报文时，桥接层须在单帧内安全降级回内置适配器且零崩溃。
- [ ] **外部后端断连恢复**：强行终止外部渲染进程后，游戏本体保持正常推进并在下一安全周期允许重建连接。
- [ ] **零跨界状态篡改**：外部渲染通道回传的任何非预期写命令在 `CommandValidationQueue` 入口即被硬拦截。
