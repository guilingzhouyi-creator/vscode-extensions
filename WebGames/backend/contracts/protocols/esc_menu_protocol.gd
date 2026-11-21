# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · ESC 系统菜单协议契约)
# 文件路径: res://backend/contracts/protocols/esc_menu_protocol.gd
# 架构定位: Declarative Protocol Contract / Action Constants
# 依赖与触发: 上游: EscMenuBackendService, RealEscMenuService, BackendProtocolCatalog | 下游: 无
# 职责说明: 单源声明 ESC 系统菜单状态读取、存储就绪探测、存盘、暂停/恢复、设置应用与双退出动作常量
# 退出语义与设计依据: 纯静态契约常量类；设计依据: ESC 系统菜单双退出与持久化诚实契约
# ==============================================================================

## EscMenuProtocol：ESC 系统菜单服务全部受控协议动作常量契约
class_name EscMenuProtocol
extends RefCounted

## ESC 系统菜单路由隶属领域标识
const DOMAIN: String = "world_state"

## 读取 ESC 菜单动态可用状态动作标识
const ACTION_GET_MENU_STATE: String = "ESC_GET_MENU_STATE"
## 探测当前环境存盘与退出就绪度动作标识
const ACTION_QUERY_READINESS: String = "ESC_QUERY_READINESS"
## 执行显式/快速存盘动作标识
const ACTION_SAVE_GAME: String = "ESC_SAVE_GAME"
## 保存并退回世界网关选档界面动作标识
const ACTION_EXIT_TO_GATEWAY: String = "ESC_EXIT_TO_GATEWAY"
## 执行直接退出游戏停机动作标识
const ACTION_QUIT_GAME: String = "ESC_QUIT_GAME"
## 从 ESC 菜单请求暂停游戏动作标识
const ACTION_PAUSE_GAME: String = "ESC_PAUSE_GAME"
## 从 ESC 菜单请求恢复游戏运行动作标识
const ACTION_RESUME_GAME: String = "ESC_RESUME_GAME"
## 通过 ESC 菜单应用游戏设置动作标识
const ACTION_APPLY_SETTINGS: String = "ESC_APPLY_SETTINGS"

## 全量 ESC 受控动作有序集合（对齐 config/domains/world_state/core.json）
const ALL_ESC_ACTIONS: Array[String] = [
	ACTION_GET_MENU_STATE,
	ACTION_QUERY_READINESS,
	ACTION_SAVE_GAME,
	ACTION_EXIT_TO_GATEWAY,
	ACTION_QUIT_GAME,
	ACTION_PAUSE_GAME,
	ACTION_RESUME_GAME,
	ACTION_APPLY_SETTINGS
]
