# ==============================================================================
# 模块归属: 前端表现层模态弹窗 (Frontend · Presentation Modals)
# 文件路径: res://frontend/presentation/modals/k_confirm_dialog.gd
# 架构定位: BaseModal Subclass / Rich Confirmation Modal
# 依赖与触发: 上游: 危险操作删档/删号/交易确认 | 下游: ModalManager, KTextInput, KComponentStyleHelper, DesignTokens
# 职责说明: 继承 BaseModal 实现标准化确认弹窗，支持危险操作可选口令输入校验（纯前缀一致提示，权威仍由后端检验）。
# 退出语义与设计依据: BaseModal 统一关闭与 FocusInputManager 协同清理原则
# ==============================================================================

## KConfirmDialog：支持危险操作校验文本输入的可复用模态确认框
class_name KConfirmDialog
extends BaseModal

const KTextInputClass = preload("res://frontend/components/k_text_input.gd")

signal confirmed(dialog_payload: Dictionary)
signal cancelled()

const MODAL_WIDTH: int = 420
const MODAL_HEIGHT: int = 220

var _column_box: VBoxContainer = null
var _title_label: Label = null
var _message_label: Label = null
var _confirm_phrase_input: KTextInput = null
var _confirm_button: Button = null
var _cancel_button: Button = null
var _required_phrase: String = ""

func _ready() -> void:
	_ensure_built()
	_refresh_content()

func _exit_tree() -> void:
	if _confirm_button != null and is_instance_valid(_confirm_button) and _confirm_button.pressed.is_connected(_on_confirm_pressed):
		_confirm_button.pressed.disconnect(_on_confirm_pressed)
	if _cancel_button != null and is_instance_valid(_cancel_button) and _cancel_button.pressed.is_connected(_on_cancel_pressed):
		_cancel_button.pressed.disconnect(_on_cancel_pressed)

func _ensure_built() -> void:
	if _column_box != null:
		return
	_column_box = KComponentStyleHelper.create_modal_shell(self, Vector2(MODAL_WIDTH, MODAL_HEIGHT), "k_modal_surface", DesignTokens.COLOR_PRIMARY, DesignTokens.SPACING_MD)

	_title_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_TITLE_MD, DesignTokens.COLOR_ACCENT_GOLD)
	_title_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_column_box.add_child(_title_label)

	_message_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_TEXT_DEFAULT)
	_message_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_message_label.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_column_box.add_child(_message_label)

	_confirm_phrase_input = KTextInputClass.new()
	_confirm_phrase_input.visible = false
	_confirm_phrase_input.text_changed_clean.connect(_on_phrase_changed)
	_column_box.add_child(_confirm_phrase_input)

	var button_row := HBoxContainer.new()
	button_row.alignment = BoxContainer.ALIGNMENT_CENTER
	button_row.add_theme_constant_override("separation", DesignTokens.SPACING_MD)
	_column_box.add_child(button_row)

	_cancel_button = Button.new()
	UIIntermediary.resolve(_cancel_button, "ui.common.dialog.cancel")
	_cancel_button.pressed.connect(_on_cancel_pressed)
	button_row.add_child(_cancel_button)

	_confirm_button = Button.new()
	UIIntermediary.resolve(_confirm_button, "ui.common.dialog.confirm")
	_confirm_button.pressed.connect(_on_confirm_pressed)
	button_row.add_child(_confirm_button)

func _render_from_snapshot() -> void:
	_ensure_built()
	_refresh_content()

func _refresh_content() -> void:
	if _title_label == null:
		return
	var title_key := str(snapshot.get("title_key", snapshot.get("title", "ui.common.dialog.confirm")))
	var message_key := str(snapshot.get("message_key", snapshot.get("message", "")))
	KComponentStyleHelper.resolve_optional_label(_title_label, title_key)
	KComponentStyleHelper.resolve_optional_label(_message_label, message_key)
	_required_phrase = str(snapshot.get("required_phrase", ""))
	var needs_phrase := not _required_phrase.is_empty()
	_confirm_phrase_input.visible = needs_phrase
	if needs_phrase:
		_confirm_phrase_input.apply_props({
			"label_key": "ui.common.confirm_phrase_label",
			"hint_key": "ui.common.confirm_phrase_hint",
			"payload": {"text": ""}
		})
		_confirm_button.disabled = true
	else:
		_confirm_button.disabled = false

func _on_phrase_changed(current_text: String) -> void:
	if not _required_phrase.is_empty():
		_confirm_button.disabled = (current_text != _required_phrase)

func _on_confirm_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	var payload_out := {"confirmed": true, "typed_phrase": _confirm_phrase_input.get_text()}
	confirmed.emit(payload_out)
	ModalManager.get_instance().close_modal(self)
	close_modal(payload_out)

func _on_cancel_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	cancelled.emit()
	ModalManager.get_instance().close_modal(self)
	close_modal({"confirmed": false})
