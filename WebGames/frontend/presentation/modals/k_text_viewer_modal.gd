# ==============================================================================
# 模块归属: 前端表现层模态弹窗 (Frontend · Presentation Modals)
# 文件路径: res://frontend/presentation/modals/k_text_viewer_modal.gd
# 架构定位: BaseModal Subclass / EULA, Privacy & Help Text Viewer Modal
# 依赖与触发: 上游: 账号注册协议预览/帮助说明 | 下游: ModalManager, KComponentStyleHelper, DesignTokens
# 职责说明: 继承 BaseModal 呈现只读可滚动协议/条款/操作指引长文本。
# 退出语义与设计依据: BaseModal 生命周期清理契约
# ==============================================================================

## KTextViewerModal：通用只读协议条款与帮助文档模态框
class_name KTextViewerModal
extends BaseModal

const MODAL_WIDTH: int = 560
const MODAL_HEIGHT: int = 380

var _column_box: VBoxContainer = null
var _title_label: Label = null
var _body_rich: RichTextLabel = null
var _close_button: Button = null

func _ready() -> void:
	_ensure_built()
	_refresh_text()

func _exit_tree() -> void:
	if _close_button != null and is_instance_valid(_close_button) and _close_button.pressed.is_connected(_on_close_pressed):
		_close_button.pressed.disconnect(_on_close_pressed)

func _ensure_built() -> void:
	if _column_box != null:
		return
	_column_box = KComponentStyleHelper.create_modal_shell(self, Vector2(MODAL_WIDTH, MODAL_HEIGHT), "k_modal_text_viewer", DesignTokens.COLOR_PRIMARY, DesignTokens.SPACING_SM)

	_title_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_TITLE_MD, DesignTokens.COLOR_ACCENT_GOLD)
	_title_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_column_box.add_child(_title_label)

	_body_rich = RichTextLabel.new()
	_body_rich.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_body_rich.bbcode_enabled = true
	_column_box.add_child(_body_rich)

	_close_button = Button.new()
	UIIntermediary.resolve(_close_button, "ui.common.dialog.ok")
	_close_button.pressed.connect(_on_close_pressed)
	_column_box.add_child(_close_button)

func _render_from_snapshot() -> void:
	_ensure_built()
	_refresh_text()

func _refresh_text() -> void:
	if _title_label == null:
		return
	var title_key := str(snapshot.get("title_key", "ui.fe01.register.eula_title"))
	var body_key := str(snapshot.get("body_key", "ui.fe01.register.eula_body"))
	KComponentStyleHelper.resolve_optional_label(_title_label, title_key)
	var body_text := UIIntermediary.text(body_key) if body_key.begins_with("ui.") else body_key
	_body_rich.text = body_text

func _on_close_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	ModalManager.get_instance().close_modal(self)
	close_modal({"closed": true})
