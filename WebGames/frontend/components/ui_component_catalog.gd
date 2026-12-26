# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Component & Screen Catalog)
# 文件路径: res://frontend/components/ui_component_catalog.gd
# 架构定位: Config-Driven Fast Component & Route Locator Registry
# 依赖与触发: 上游: 开发定位查询, 导航验证与改造脚本 | 下游: GameConfig (frontend.ui/ui_registry)
# 职责说明: 从 frontend.ui 配置读取全量可复用组件与画面元信息，实现语义键到文件路径 O(1) 定位。
# 退出语义与设计依据: 配置驱动单源索引与快速可定位改造成本控制原则
# ==============================================================================

## UIComponentCatalog：组件与视图元数据快速定位目录
class_name UIComponentCatalog
extends RefCounted

const CONFIG_SECTION: String = "frontend.ui"
const REGISTRY_KEY: String = "ui_registry"

## 读取完整 UI 组件与界面注册表字典
static func get_registry() -> Dictionary:
	return GameConfig.get_dict(CONFIG_SECTION, REGISTRY_KEY, {})

## 按语义标识查询组件元数据（script_path / category / props_contract），兼容 PascalCase 与 snake_case 键名
static func find_component_meta(component_identifier: String) -> Dictionary:
	var registry_map: Dictionary = get_registry()
	var components_map: Variant = registry_map.get("components", {})
	if components_map is Dictionary:
		var typed_map := components_map as Dictionary
		if typed_map.has(component_identifier):
			var direct_entry: Variant = typed_map.get(component_identifier, {})
			if direct_entry is Dictionary:
				return (direct_entry as Dictionary).duplicate(true)
		var snake_key := _pascal_to_snake(component_identifier)
		if typed_map.has(snake_key):
			var snake_entry: Variant = typed_map.get(snake_key, {})
			if snake_entry is Dictionary:
				return (snake_entry as Dictionary).duplicate(true)
	return {}

static func _pascal_to_snake(raw_identifier: String) -> String:
	var output_chars: PackedStringArray = []
	for letter_index in range(raw_identifier.length()):
		var letter := raw_identifier.substr(letter_index, 1)
		var lowered := letter.to_lower()
		if letter != lowered and letter_index > 0:
			output_chars.append("_")
		output_chars.append(lowered)
	return "".join(output_chars)

## 按路由标识查询页面元数据（scene_path / fsm_state / layer）
static func find_screen_meta(screen_identifier: String) -> Dictionary:
	var registry_map: Dictionary = get_registry()
	var screens_map: Variant = registry_map.get("screens", {})
	if screens_map is Dictionary and (screens_map as Dictionary).has(screen_identifier):
		var found_entry: Variant = (screens_map as Dictionary).get(screen_identifier, {})
		if found_entry is Dictionary:
			return (found_entry as Dictionary).duplicate(true)
	return {}

## 返回已登记的全部组件脚本路径列表（供护栏验证与工具枚举）
static func list_registered_component_paths() -> Array[String]:
	var collected_paths: Array[String] = []
	var registry_map: Dictionary = get_registry()
	var components_map: Variant = registry_map.get("components", {})
	if components_map is Dictionary:
		for component_key in (components_map as Dictionary).keys():
			var entry_map: Variant = (components_map as Dictionary).get(component_key, {})
			if entry_map is Dictionary:
				var script_path := str((entry_map as Dictionary).get("script_path", ""))
				if not script_path.is_empty():
					collected_paths.append(script_path)
	return collected_paths
