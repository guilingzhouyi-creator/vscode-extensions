# ==============================================================================
# 模块归属: Frontend / UIInfrastructure
# 文件路径: res://frontend/ui_infrastructure/drawer_manager.gd
# 架构定位: UI 基础设施边缘侧滑抽屉管理器，统一控制单实例侧滑抽屉与背景遮罩交互
# 依赖与触发: 依赖 DesignTokens 与 ModalManager 遮罩创建助手，由 AppRoot 绑定宿主层并由视图触发
# 职责说明: 管理从屏幕左/右/底侧滑出的抽屉面板（快速背包、任务速查、队伍面板）
# 退出语义与设计依据: 打开新抽屉前先关闭旧抽屉以维持单抽屉互斥不变式，点击背景遮罩自动安全收起
# ==============================================================================
## DrawerManager：边缘侧滑抽屉管理器，负责抽屉停靠锚点、互斥开关与遮罩协同
class_name DrawerManager
extends Node

enum EdgeSide {
	LEFT,
	RIGHT,
	BOTTOM,
	TOP
}

signal drawer_opened(drawer: Control, side: EdgeSide)
signal drawer_closed(drawer: Control)

static var _instance: DrawerManager
## 获取抽屉管理器全局单例
static func get_instance() -> DrawerManager:
	if _instance == null:
		_instance = DrawerManager.new()
		_instance.name = "DrawerManager"
	return _instance

## 重置抽屉管理器静态单例并同步释放持有的抽屉与遮罩节点
static func reset_instance() -> void:
	if _instance != null and is_instance_valid(_instance):
		ModalManager.detach_and_free_node(_instance._active_drawer)
		_instance._active_drawer = null
		ModalManager.detach_and_free_node(_instance._backdrop)
		_instance._backdrop = null
		_instance._drawer_container = null
		_instance._target_layer = null
		ModalManager.detach_and_free_node(_instance)
	_instance = null

var _target_layer: CanvasLayer
var _drawer_container: Control
var _active_drawer: Control
var _backdrop: ColorRect

## 绑定抽屉挂载的 CanvasLayer 与承载容器
func bind_layer(target_layer: CanvasLayer, target_container: Control = null) -> void:
	_target_layer = target_layer
	_drawer_container = target_container if target_container != null else ModalManager.ensure_fallback_container(target_layer, "DrawerManagerFallbackContainer")
	_backdrop = ModalManager.ensure_backdrop_for_container(_drawer_container, _backdrop, "DrawerBackdrop", _on_backdrop_input)

## 打开抽屉
func open_drawer(drawer: Control, side: EdgeSide = EdgeSide.RIGHT) -> bool:
	if drawer == null:
		return false

	if _active_drawer != null and _active_drawer != drawer:
		close_drawer(_active_drawer)

	if _drawer_container != null and drawer.get_parent() != _drawer_container:
		_drawer_container.add_child(drawer)

	_active_drawer = drawer
	drawer.visible = true

	# 设置锚点
	match side:
		EdgeSide.LEFT:
			drawer.set_anchors_and_offsets_preset(Control.PRESET_LEFT_WIDE)
		EdgeSide.RIGHT:
			drawer.set_anchors_and_offsets_preset(Control.PRESET_RIGHT_WIDE)
		EdgeSide.BOTTOM:
			drawer.set_anchors_and_offsets_preset(Control.PRESET_BOTTOM_WIDE)
		EdgeSide.TOP:
			drawer.set_anchors_and_offsets_preset(Control.PRESET_TOP_WIDE)

	if _backdrop != null:
		_backdrop.visible = true
		if drawer.get_parent() == _drawer_container:
			_drawer_container.move_child(_backdrop, max(0, drawer.get_index() - 1))

	FocusInputManager.get_instance().push_focus_trap(drawer)
	drawer_opened.emit(drawer, side)
	return true

## 关闭当前抽屉
func close_drawer(drawer: Control = null) -> void:
	var target_drawer: Control = drawer if drawer != null else _active_drawer
	if target_drawer == null:
		return

	if target_drawer == _active_drawer:
		_active_drawer = null

	target_drawer.visible = false
	if _backdrop != null:
		_backdrop.visible = false

	FocusInputManager.get_instance().pop_focus_trap()
	drawer_closed.emit(target_drawer)

## 获取当前处于打开状态的抽屉控件
func get_active_drawer() -> Control:
	return _active_drawer

## 查询当前是否存在处于打开状态的抽屉
func is_drawer_open() -> bool:
	return _active_drawer != null

func _on_backdrop_input(input_event: InputEvent) -> void:
	if input_event is InputEventMouseButton and input_event.pressed and input_event.button_index == MOUSE_BUTTON_LEFT:
		close_drawer()
