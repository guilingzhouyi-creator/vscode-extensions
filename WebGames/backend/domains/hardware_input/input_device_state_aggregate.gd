# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/hardware_input/input_device_state_aggregate.gd
# 架构定位: Domain Entity / Aggregate Root
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/hardware_input.json | 信号: EventBus 领域广播
# 职责说明: 监听键盘/鼠标/手柄/触屏输入状态、死区滤波配置与动作重映射表
# 退出语义与设计依据: 业务域第一性原理 / 架构设计规范
# ==============================================================================

## InputDeviceStateAggregate：Domain Entity / Aggregate Root
class_name InputDeviceStateAggregate
extends RefCounted

enum ActiveInputDevice {
	KEYBOARD_AND_MOUSE, # 键盘与鼠标
	GAMEPAD_CONTROLLER, # 游戏手柄 (XInput / DualShock / DirectInput)
	TOUCH_SCREEN # 移动端/触摸屏
}

var current_device: ActiveInputDevice = ActiveInputDevice.KEYBOARD_AND_MOUSE
var last_input_timestamp_ms: int = 0
var gamepad_device_id: int = 0

# 摇杆滤波配置
var stick_deadzone_inner: float = GameConfig.get_float("domains.hardware_input", "stick_deadzone/inner", 0.15) # 内部死区 (防物理漂移)
var stick_deadzone_outer: float = GameConfig.get_float("domains.hardware_input", "stick_deadzone/outer", 0.95) # 外部死区 (全速饱和)
var mouse_sensitivity_scalar: float = GameConfig.get_float("domains.hardware_input", "mouse/sensitivity_scalar", 1.0)

# 动作按键映射字典 (action_name -> Array[String])，支持配置表 keyboard_shortcuts 覆盖扩展
var action_mappings: Dictionary = {
	"move_north": ["Key_W", "Joypad_Up"],
	"move_south": ["Key_S", "Joypad_Down"],
	"move_east": ["Key_D", "Joypad_Right"],
	"move_west": ["Key_A", "Joypad_Left"],
	"interact": ["Key_E", "Joypad_ButtonA"],
	"open_inventory": ["Key_I", "Joypad_ButtonY"],
	"cast_spell": ["Key_Q", "Joypad_ButtonX"],
	"toggle_escape_menu": ["Key_Escape", "Joypad_Start"]
}

# Tab 双击组合检测器（聊天命令智能补全联动，窗口期配置驱动）
var tab_double_tap: TabDoubleTapDetector = TabDoubleTapDetector.new()

## 合并键鼠配置键与既有手柄 Joypad_* 按键绑定，防止配置覆盖丢失手柄映射
static func _merge_joypad_keys(raw_keys: Array, existing: Array) -> Array:
	var merged: Array = raw_keys.duplicate()
	for binding_key in existing:
		if str(binding_key).begins_with("Joypad_") and not (binding_key in merged):
			merged.append(binding_key)
	return merged

const EMPTY_KEY_ARRAY: Array = []

func _init() -> void:
	var configured_shortcuts: Dictionary = GameConfig.get_dict("domains.hardware_input", "keyboard_shortcuts", {})
	for action_key in configured_shortcuts.keys():
		var raw_keys: Variant = configured_shortcuts[action_key]
		if raw_keys is Array:
			var existing: Array = action_mappings.get(action_key, EMPTY_KEY_ARRAY)
			action_mappings[str(action_key)] = _merge_joypad_keys(raw_keys as Array, existing)

## 解析 ESC 菜单栏动作路由配置（domains.hardware_input escape_menu_actions）
static func resolve_escape_menu_action(action_key: String) -> Dictionary:
	var menu_config: Dictionary = GameConfig.get_dict("domains.hardware_input", "escape_menu_actions", {})
	if not menu_config.has(action_key):
		return {"success": false, "error_code": "UNKNOWN_ESCAPE_ACTION", "action_key": action_key}
	var entry: Dictionary = menu_config[action_key]
	var action_payload := entry.duplicate(true)
	action_payload["success"] = true
	action_payload["action_key"] = action_key
	return action_payload

## 按当前设备输出 UI 按键提示（手柄/键鼠各自首选绑定，空映射返回问号标识）
func get_ui_button_prompt(action_name: String) -> String:
	var bindings: Array = action_mappings.get(action_name, [])
	if bindings.is_empty():
		return "[?]"
	if current_device == ActiveInputDevice.GAMEPAD_CONTROLLER:
		for binding in bindings:
			if binding.begins_with("Joypad_"):
				return "(%s)" % binding.replace("Joypad_", "")
		return "(A)"
	else:
		for binding in bindings:
			if binding.begins_with("Key_"):
				return "[%s]" % binding.replace("Key_", "")
		return "[E]"
