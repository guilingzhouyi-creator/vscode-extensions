# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_number_stepper.gd
# 架构定位: Reusable Quantity Stepper Component (KNumberStepper)
# 依赖与触发: 上游: 商店买卖/拍卖出价/工坊制作/背包拆分 | 下游: DesignTokens, UIAudioBridge, UIIntermediary
# 职责说明: 提供受服务端上限约束的数值加减步进输入呈现，严禁在前端擅自修改库存或资产余额。
# 退出语义与设计依据: 高复用数值步进契约与对称信号解绑原则
# ==============================================================================

## KNumberStepper：支持减一/加一/最大值的可复用数量步进器组件
class_name KNumberStepper
extends HBoxContainer

signal quantity_changed(current_quantity: int)

@export var min_quantity: int = 1
@export var max_quantity: int = 99
@export var show_max_button: bool = true

var _decrease_button: Button = null
var _quantity_spinbox: SpinBox = null
var _increase_button: Button = null
var _max_button: Button = null

func _ready() -> void:
	_ensure_built()
	_sync_bounds()

func _exit_tree() -> void:
	if _decrease_button != null and is_instance_valid(_decrease_button) and _decrease_button.pressed.is_connected(_on_decrease_pressed):
		_decrease_button.pressed.disconnect(_on_decrease_pressed)
	if _increase_button != null and is_instance_valid(_increase_button) and _increase_button.pressed.is_connected(_on_increase_pressed):
		_increase_button.pressed.disconnect(_on_increase_pressed)
	if _max_button != null and is_instance_valid(_max_button) and _max_button.pressed.is_connected(_on_max_pressed):
		_max_button.pressed.disconnect(_on_max_pressed)
	if _quantity_spinbox != null and is_instance_valid(_quantity_spinbox) and _quantity_spinbox.value_changed.is_connected(_on_spinbox_changed):
		_quantity_spinbox.value_changed.disconnect(_on_spinbox_changed)

func _ensure_built() -> void:
	if _quantity_spinbox != null:
		return
	add_theme_constant_override("separation", DesignTokens.SPACING_XS)
	_decrease_button = Button.new()
	_decrease_button.text = "-"
	_decrease_button.pressed.connect(_on_decrease_pressed)
	add_child(_decrease_button)

	_quantity_spinbox = SpinBox.new()
	_quantity_spinbox.step = 1
	_quantity_spinbox.rounded = true
	_quantity_spinbox.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_quantity_spinbox.value_changed.connect(_on_spinbox_changed)
	add_child(_quantity_spinbox)

	_increase_button = Button.new()
	_increase_button.text = "+"
	_increase_button.pressed.connect(_on_increase_pressed)
	add_child(_increase_button)

	_max_button = Button.new()
	_max_button.visible = show_max_button
	UIIntermediary.resolve(_max_button, "ui.common.max")
	_max_button.pressed.connect(_on_max_pressed)
	add_child(_max_button)

func _sync_bounds() -> void:
	if _quantity_spinbox == null:
		return
	var clamped_min := mini(min_quantity, max_quantity)
	var clamped_max := maxi(min_quantity, max_quantity)
	_quantity_spinbox.min_value = float(clamped_min)
	_quantity_spinbox.max_value = float(clamped_max)
	_quantity_spinbox.value = float(clampi(int(_quantity_spinbox.value), clamped_min, clamped_max))

## 注入统一组件属性（disabled / payload.{min_quantity, max_quantity, quantity, show_max}）
func apply_props(props_payload: Dictionary) -> void:
	_ensure_built()
	var nested_payload: Variant = props_payload.get("payload", {})
	if nested_payload is Dictionary:
		var detail_map := nested_payload as Dictionary
		min_quantity = int(detail_map.get("min_quantity", min_quantity))
		max_quantity = int(detail_map.get("max_quantity", max_quantity))
		show_max_button = bool(detail_map.get("show_max", show_max_button))
		_max_button.visible = show_max_button
		_sync_bounds()
		if detail_map.has("quantity"):
			set_quantity_no_signal(int(detail_map.get("quantity", min_quantity)))
	var is_disabled := bool(props_payload.get("disabled", false))
	_decrease_button.disabled = is_disabled
	_increase_button.disabled = is_disabled
	_max_button.disabled = is_disabled
	_quantity_spinbox.editable = not is_disabled

## 无信号静默更新数量
func set_quantity_no_signal(target_quantity: int) -> void:
	_ensure_built()
	var clamped_value := clampi(target_quantity, mini(min_quantity, max_quantity), maxi(min_quantity, max_quantity))
	_quantity_spinbox.set_value_no_signal(float(clamped_value))

## 获取当前选定整数数量
func get_quantity() -> int:
	if _quantity_spinbox == null:
		return min_quantity
	return int(round(_quantity_spinbox.value))

func _on_decrease_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	_quantity_spinbox.value = float(maxi(min_quantity, get_quantity() - 1))

func _on_increase_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	_quantity_spinbox.value = float(mini(max_quantity, get_quantity() + 1))

func _on_max_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	_quantity_spinbox.value = float(max_quantity)

func _on_spinbox_changed(next_value: float) -> void:
	quantity_changed.emit(int(round(next_value)))
