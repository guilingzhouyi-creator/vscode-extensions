# 卡拉尔世界引擎 · 艺术与媒体资产制作规格与安全指南 (Art & Assets Guide)

> [!NOTE]
> **【指南定位与规范版本】**
> 本指南为 Tier 2（视听增强包）与 Tier 3（全局大魔改包）创作者提供权威的美术、音频、字体、模型与着色器工程规格，阐明虚拟寻址协议 `mod://` 的使用约定，明确单文件大小与总包配额红线，并严禁暴露任何宿主内部资产路径与底层代码细节。

---

## 一、 模组资产目录拓扑 (`assets/`)

模组包内的全部静态多媒体资产必须集中存放于扩展包根目录下的 `assets/` 子目录中：

```text
my_mod/
└── assets/
    ├── manifest.json           # 【必需】由 kalar-mod cook 自动生成与校验的 SHA-256 清单
    ├── media/
    │   └── cutscenes/          # 剧情过场视频（仅放行 .ogv）
    ├── textures/               # 纹理与立绘（.png / .webp）
    │   ├── ui/                 # 界面框体、按钮皮肤与状态图标
    │   ├── portraits/          # 角色身世与 NPC 立绘
    │   └── backgrounds/        # 场景插画与背景底图
    ├── audio/                  # 音频资产（.ogg / .wav）
    │   ├── bgm/                # 背景音乐流式音轨
    │   ├── sfx/                # 界面与世界事件音效
    │   └── voice/              # 剧情角色语音
    ├── models/                 # 3D 场景或实体模型（.gltf / .glb）
    ├── fonts/                  # 字体文件（.ttf / .otf）
    └── shaders/                # 纯文本着色器源码（.gdshader）
```

---

## 二、 官方支持格式白名单与体积红线

所有资产必须严格匹配下表扩展名白名单与单文件上限（与 `kalar-mod cook` 及 `assets_manifest.schema.json` 校验口径完全一致）：

| 资产类别 (`type`) | 支持扩展名白名单 | 严禁扩展名 | 单文件体积上限 | 技术指标建议 |
| :--- | :--- | :--- | :---: | :--- |
| `image`（纹理与立绘） | `.png`, `.webp` | `.bmp`, `.tiff`, `.gif` | `<= 15 MB` | 分辨率上限 `4096 × 4096`；推荐 sRGB + Alpha 通道的 `WebP` |
| `audio`（背景音与音效） | `.ogg`, `.wav` | `.mp3`, `.flac`, `.midi` | `<= 30 MB` | 背景音乐推荐 `44.1 / 48 kHz` `.ogg`；短音效可使用 `16-bit PCM .wav` |
| `font`（排版字体） | `.ttf`, `.otf` | `.woff2`, `.eot`, `.fon` | `<= 10 MB` | UTF-8 常用字符全覆盖；注意 `assets/` 门禁放行 `.ttf`/`.otf`，不含 `.woff2` |
| `shader`（着色器） | `.gdshader`（纯文本） | `.gdc`, `.spv` | `<= 10 MB` | Godot 4.x 明文着色器；支持 `canvas_item` / `spatial` / `particles`；建议精简在 `256 KB` 内 |
| `model`（3D 模型） | `.gltf`, `.glb` | `.fbx`, `.blend`, `.tscn` | `<= 30 MB` | 建议使用内嵌贴图的紧凑 `.glb` 资源 |
| `video`（过场视频） | `.ogv` | `.mp4`, `.webm`, `.avi`, `.mkv` | `<= 50 MB` | 分辨率建议 `<= 1920 × 1080`（`30/60 fps`），流式 Theora 视频 |

---

## 三、 整包资源配额分布建议 (Package Budget)

```mermaid
pie title 典型 Tier 2 模组资产容量配额分布建议 (推荐总包 <= 100MB)
    "纹理与立绘 (WebP/PNG)" : 55
    "背景音乐与音效 (OGG/WAV)" : 30
    "字体与 3D 模型" : 10
    "着色器与清单元数据" : 5
```

- **总包推荐规模**：单个 Tier 2 视听增强包解压后推荐控制在 **`100 MB`** 以内，硬上限 **`250 MB`**，以保证轻量下载、快速哈希校验与各端加载稳定性。

---

## 四、 `mod://` 虚拟资产寻址与路径沙箱

### 1. 统一寻址格式

所有模组配置文件（如自定义主题、界面样式、立绘引用或事件音频线索）必须使用 `mod://` 虚拟 URI，严禁写入宿主机盘符或绝对路径：

```text
mod://<pack_id>/assets/<subpath>
```

**合规示例**：
- `mod://mod_valan_origins/assets/textures/portraits/scout.webp`
- `mod://mod_valan_origins/assets/audio/sfx/wind_howl.ogg`
- `mod://mod_valan_origins/assets/media/cutscenes/intro.ogv`

### 2. 路径解析与安全隔离守卫

```mermaid
flowchart TD
    URI["mod://<pack_id>/assets/subpath"] --> SchemeCheck{"协议头是否为 mod:// ?"}
    SchemeCheck -- "否" --> Reject["拒绝解析 (非法协议头)"]
    SchemeCheck -- "是" --> PackResolve["定位已装配 mod 的物理根目录"]
    PackResolve --> Traverse{"是否包含 '..' / './' / 盘符或非法字符?"}
    Traverse -- "是" --> SecTrap["触发安全阻断: ERR_SECURITY_PATH_TRAVERSAL"]
    Traverse -- "否" --> InSandbox{"规范化路径是否严格位于 pack_dir/assets/ 内?"}
    InSandbox -- "否" --> SecTrap
    InSandbox -- "是" --> Allow["授权流式读取对应受控资产"]
```

- **穿透拦截**：任何包含 `..`、`\`、盘符（如 `C:`）或越出 `assets/` 的软链接均会在沙箱解析期被直接阻断。

---

## 五、 零可执行安全红线 (Zero Executable Policy)

卡拉尔世界引擎只支持声明式纯数据与受控媒体资产，静态审计工具与运行时加载器将递归拦截以下禁止扩展名：
- **可执行程序与动态库**：`.exe`, `.dll`, `.sys`, `.com`, `.scr`, `.msi`, `.so`, `.dylib`, `.bin`, `.app`, `.elf`
- **外部脚本与字节码**：`.bat`, `.cmd`, `.sh`, `.ps1`, `.vbs`, `.js`, `.py`, `.pyc`, `.pyd`, `.wasm`, `.class`, `.luac`
- **预编译二进制着色器**：`.gdc`, `.spv`

> `.gdshader` 仅允许可读 UTF-8 明文源码，且禁止死循环宏或未受控着色器扩展指令。

---

## 六、 资产清单契约 (`assets/manifest.json`)

凡包含 `assets/` 的 Tier 2 与 Tier 3 模组，必须运行 `python mod_sdk/tools/kalar_mod.py cook <mod_dir>` 自动生成或校验 `assets/manifest.json`（Schema 契约见 [`../schemas/assets_manifest.schema.json`](../schemas/assets_manifest.schema.json)）：

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "manifest_version": "1.0.0",
  "pack_id": "mod_valan_origins",
  "asset_count": 2,
  "total_size_bytes": 412500,
  "assets": [
    {
      "path": "assets/textures/portraits/scout.webp",
      "type": "image",
      "virtual_uri": "mod://mod_valan_origins/assets/textures/portraits/scout.webp",
      "size_bytes": 284100,
      "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
      "metadata": {
        "width": 1024,
        "height": 1024
      }
    },
    {
      "path": "assets/audio/sfx/blade_slash.wav",
      "type": "audio",
      "virtual_uri": "mod://mod_valan_origins/assets/audio/sfx/blade_slash.wav",
      "size_bytes": 128400,
      "sha256": "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb",
      "metadata": {
        "sample_rate": 44100,
        "channels": 2,
        "duration_seconds": 1.45
      }
    }
  ],
  "security": {
    "sandbox_verified": true,
    "scan_timestamp": 1791806400
  }
}
```

- **完整性防篡改**：加载期若物理文件的 SHA-256 与清单记录不一致，将被拒绝加载并触发提示，杜绝脏资源注入渲染管线。
- **元数据伴生文件豁免**：开发期若存在引擎伴生后缀（`.import`, `.uid`, `.tmp`），烘焙扫描器会自动跳过而不将其计入清单条目。

---

## 七、 部署模式与缺失降级保证

1. **标准模组挂载目录**：玩家或创作者可将合规目录或 `.kmod` 包放置于便携目录（`<game_dir>/mods/`、`<game_dir>/mods/narratives/`）或用户沙盒目录（`<user_data>/mods/`、`<user_data>/mods/narratives/`）。
2. **多包资产优先级**：若高优先级模组与低优先级模组声明了相同的 `virtual_uri`，以 `pack.json` 中 `priority` 较大者生效。
3. **无阻塞文字兜底（Graceful Fallback）**：若个别可选图片、音频或过场资产在目标设备缺失或校验降级，引擎会自动切换回纯文字提示或占位表现继续运行，绝不因非关键媒体缺失导致崩溃或卡死；同时错误提示严格脱敏，不暴露宿主机绝对目录结构。
