# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · 后端路径常量真源)
# 文件路径: res://backend/contracts/constants/backend_path_constants.gd
# 架构定位: Declarative Constants Contract / Storage & Config Paths
# 依赖与触发: 上游: 全域后端领域与持久化网关 | 下游: 无外部依赖 | 配置: config/infrastructure/persistence.json | 信号: 无
# 职责说明: 统一收敛后端读写使用的虚拟路径前缀与目录常量，消除各服务中散落的路径字面量。
# 退出语义与设计依据: 纯声明式常量契约；设计依据: 单一真源常量化与路径防逃逸规范
# ==============================================================================

## BackendPathConstants：后端虚拟路径与存储根目录单一真源常量表
class_name BackendPathConstants
extends RefCounted

const DIR_CONFIG_ROOT: String = "res://config/" # 配置文件根目录
const FILE_CONFIG_BUNDLE: String = "res://config/config.kdat" # 系统主配置文件合集包路径
const FILE_ERRORS_CATALOG: String = "res://config/infrastructure/errors_catalog.json" # 官方错误码目录路径
const FILE_CONTRACTS_CONFIG: String = "res://config/infrastructure/contracts.json" # 跨端契约配置路径

const DIR_MODS_NARRATIVES: String = "res://mods/narratives/" # 内置叙事模组包默认目录
const DIR_USER_MODS: String = "user://mods/" # 第三方外部模组根目录

const DIR_USER_SAVES: String = "user://saves/" # 通用存档根目录
const DIR_OFFLINE_VAULT: String = "user://offline_vault/" # 单机离线保险库根目录
const DIR_ONLINE_CACHE: String = "user://online_cache/" # 联机隔离缓存根目录
const DIR_USER_ACCOUNTS: String = "user://accounts/" # 账户档案持久化根目录
const DIR_USER_LOGS: String = "user://logs/" # 日志导出默认目录

## 构建世界模组清单保存路径
static func build_world_mod_manifest_path(world_identifier: String, manifest_filename: String) -> String:
	return "user://worlds/sp/" + world_identifier + "/" + manifest_filename

## 构建槽位存档导出文件路径
static func build_slot_export_path(slot_identifier: String) -> String:
	return DIR_USER_SAVES + slot_identifier + "_export.json"

## 构建离线保险库存档文件路径
static func build_offline_vault_save_path(slot_identifier: String) -> String:
	return DIR_OFFLINE_VAULT + slot_identifier.to_lower() + ".sav"
