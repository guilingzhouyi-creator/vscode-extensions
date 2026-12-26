# ==============================================================================
# 模块归属: 前端核心故障降级视图域 (Frontend · AppErrorView)
# 文件路径: res://frontend/views/app_error/app_error_view.gd
# 架构定位: BaseScreen 视图控制器；承接 AppLifecycleFSM.ERROR 状态呈现
# 依赖与触发: 上游: AppBootstrap / NavManager | 下游: ServiceLocator.version(), LifecycleErrorSnapshot,
# KComponentStyleHelper
# 职责说明: 在冷启动版本校验或装配异常时展示可诊断错误页面，提供重试检测与安全退出选项。
# 退出语义与设计依据: 表现层零业务裁决契约与生命周期安全退场原则
# ==============================================================================

## AppErrorView：冷启动或致命系统故障阻断展示页
class_name AppErrorView
extends BaseScreen

const KButtonClass = preload("res://frontend/components/k_button.gd")
const CARD_WIDTH: int = 520
const CARD_HEIGHT: int = 280

var _title_label: Label = null
var _code_label: Label = null
var _detail_label: Label = null
var _retry_button: KButton = null
var _quit_button: KButton = null

func _ready() -> void:
	_ensure_built()
	if navigation_params.is_empty():
		_render_from_snapshot()
	UIIntermediary.adapt_view(self)

func _ensure_built() -> void:
	if _title_label != null:
		return
	var column_box := KComponentStyleHelper.create_centered_card_shell(
		self,
		Vector2(CARD_WIDTH, CARD_HEIGHT),
		"k_app_error_panel",
		DesignTokens.COLOR_DANGER_DEFAULT,
		DesignTokens.SPACING_MD
	)

	_title_label = KComponentStyleHelper.create_styled_label("ui.app_error.title", DesignTokens.FONT_SIZE_TITLE_LG, DesignTokens.COLOR_DANGER_DEFAULT)
	_title_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	column_box.add_child(_title_label)

	_code_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_WARNING_DEFAULT)
	_code_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	column_box.add_child(_code_label)

	_detail_label = KComponentStyleHelper.create_styled_label("ui.app_error.default_detail", DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_TEXT_DEFAULT)
	_detail_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_detail_label.size_flags_vertical = Control.SIZE_EXPAND_FILL
	column_box.add_child(_detail_label)

	var button_row := HBoxContainer.new()
	button_row.alignment = BoxContainer.ALIGNMENT_CENTER
	button_row.add_theme_constant_override("separation", DesignTokens.SPACING_MD)
	column_box.add_child(button_row)

	_retry_button = KButtonClass.new()
	UIIntermediary.resolve(_retry_button, "ui.common.retry")
	connect_managed(_retry_button.debounced_pressed, _on_retry_pressed)
	button_row.add_child(_retry_button)

	_quit_button = KButtonClass.new()
	_quit_button.variant = KButtonClass.StyleVariant.DANGER
	UIIntermediary.resolve(_quit_button, "ui.esc.action.quit_game")
	connect_managed(_quit_button.debounced_pressed, _on_quit_pressed)
	button_row.add_child(_quit_button)

## 接收导航参数中携带的错误快照并刷新显示
func on_screen_enter(screen_parameters: Dictionary = {}) -> void:
	super.on_screen_enter(screen_parameters)
	if not screen_parameters.is_empty():
		apply_snapshot(screen_parameters)

func _render_from_snapshot() -> void:
	_ensure_built()
	var parsed := LifecycleErrorSnapshot.from_dictionary(snapshot)
	var title_key := parsed.title_key if not parsed.title_key.is_empty() else "ui.app_error.title"
	KComponentStyleHelper.resolve_optional_label(_title_label, title_key)
	_code_label.text = parsed.error_code
	_code_label.visible = not parsed.error_code.is_empty()
	if not parsed.detail_text.is_empty():
		_detail_label.text = parsed.detail_text
	else:
		var message_key := parsed.message_key if not parsed.message_key.is_empty() else "ui.app_error.default_detail"
		KComponentStyleHelper.resolve_optional_label(_detail_label, message_key)
	_retry_button.visible = parsed.is_retryable

func _on_retry_pressed() -> void:
	var version_service := ServiceLocator.get_instance().version()
	if version_service == null:
		return
	_retry_button.is_loading = true
	version_service.check_version_async(func(version_reply: Dictionary) -> void:
		if is_instance_valid(_retry_button):
			_retry_button.is_loading = false
		if bool(version_reply.get("compatible", false)):
			AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.AUTHENTICATING)
			NavManager.get_instance().replace_screen("account_entry")
		else:
			apply_snapshot({
				"error_code": str(version_reply.get("reason", "ERR_VERSION_INCOMPATIBLE")),
				"detail_text": str(version_reply.get("version", ""))
			})
	)

func _on_quit_pressed() -> void:
	var lifecycle_service := ServiceLocator.get_instance().lifecycle()
	if lifecycle_service != null:
		lifecycle_service.force_shutdown_async("", "", {"reason": "APP_ERROR_EXIT"}, func(_shutdown_reply: Dictionary) -> void:
			if get_tree() != null and DisplayServer.get_name() != "headless":
				get_tree().quit()
		)
	elif get_tree() != null and DisplayServer.get_name() != "headless":
		get_tree().quit()
