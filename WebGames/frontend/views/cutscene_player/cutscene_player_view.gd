# ==============================================================================
# 模块归属: 前端表现层 (Frontend · 全屏媒体播放视口 (Media Presentation))
# 文件路径: res://frontend/views/cutscene_player/cutscene_player_view.gd
# 架构定位: Fullscreen Hardware-Accelerated Video Player & Text Placeholder View Component
# 依赖与触发: 上游: CutscenePresenter | 下游: VideoStreamPlayer, DesignTokens
# 职责说明: 提供全屏硬件加速 CG 视频播放与无艺术资源时的文字演出播映（Text Placeholder）；
#           负责黑屏淡入淡出、高精度字幕叠加、时间码倒计时与长按跳过互锁反馈；
#           严格遵循单向快照注入 (apply_snapshot)，零内部业务逻辑与零硬编码文案。
# 退出语义与设计依据: 表现层快照单向绑定与防误触跳过互锁规约 (Inv-VIEW-INJECTION-1 / Inv-SKIP-INTERLOCK-2)
# ==============================================================================

## CutscenePlayerView：全屏硬件加速 CG 视频播放与通用无视频文字视口
class_name CutscenePlayerView
extends BaseScreen

const KStatusBarClass = preload("res://frontend/components/k_status_bar.gd")

const THEME_FONT_SIZE: String = "font_size"
const THEME_FONT_COLOR: String = "font_color"
const PLACEHOLDER_PANEL_EXTENTS := Vector2(600, 240)
const SUBTITLE_FONT_SIZE: int = 22
const SUBTITLE_OUTLINE_SIZE: int = 4
const SUBTITLE_OFFSET_BOTTOM: int = -40
const SUBTITLE_OFFSET_TOP: int = -120
const PLACEHOLDER_BADGE_FONT_SIZE: int = 14
const PLACEHOLDER_TITLE_FONT_SIZE: int = 24
const PLACEHOLDER_BODY_FONT_SIZE: int = 16
const PLACEHOLDER_PROGRESS_SIZE := Vector2(400, 6)
const SKIP_BOX_OFFSET_LEFT: int = -220
const SKIP_BOX_OFFSET_TOP: int = 24
const SKIP_BOX_OFFSET_RIGHT: int = -24
const SKIP_BOX_OFFSET_BOTTOM: int = 60
const SKIP_TIP_FONT_SIZE: int = 14
const SKIP_PROGRESS_SIZE := Vector2(80, 8)
const PROGRESS_MIN: float = 0.0
const PROGRESS_MAX: float = 1.0
const DEFAULT_SKIP_HOLD_SEC: float = 0.3
const DEFAULT_FADE_SEC: float = 0.5
const DEFAULT_PLACEHOLDER_SEC: float = 3.0
const MIN_FADE_DURATION_SEC: float = 0.1
const MIN_DURATION_EPSILON: float = 0.01
const TENTHS_MULTIPLIER: float = 10.0
const SKIP_DECAY_RATE: float = 2.0

signal playback_finished()
signal skip_requested()

var _video_player: VideoStreamPlayer = null
var _backdrop_rect: ColorRect = null
var _fade_rect: ColorRect = null
var _subtitle_label: Label = null
var _skip_prompt_box: HBoxContainer = null
var _skip_tip_label: Label = null
var _skip_progress_bar: ProgressBar = null

# 无视频文字演出节点
var _placeholder_container: VBoxContainer = null
var _placeholder_badge: Label = null
var _placeholder_title_label: Label = null
var _placeholder_text_label: Label = null
var _placeholder_timer_label: Label = null
var _placeholder_progress_bar: ProgressBar = null

var _current_request: Dictionary = {}
var _is_skippable: bool = true
var _is_holding_skip: bool = false
var _hold_time: float = PROGRESS_MIN
var _hold_threshold: float = DEFAULT_SKIP_HOLD_SEC

var _is_placeholder_mode: bool = false
var _placeholder_elapsed: float = PROGRESS_MIN
var _placeholder_duration: float = DEFAULT_PLACEHOLDER_SEC
var _last_placeholder_tenths: int = -1

# ==============================================================================
# 一、节点装配与视口初始化
# ==============================================================================

func _ready() -> void:
	_ensure_assembled()

func _ensure_assembled() -> void:
	if _backdrop_rect != null:
		return
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_STOP # 阻断下层点击

	# 1. 底层纯黑背景
	_backdrop_rect = ColorRect.new()
	_backdrop_rect.name = "BackdropRect"
	_backdrop_rect.color = Color.BLACK
	_backdrop_rect.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	add_child(_backdrop_rect)

	# 2. 硬件加速视频播放器
	_video_player = VideoStreamPlayer.new()
	_video_player.name = "VideoStreamPlayer"
	_video_player.expand = true
	_video_player.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	connect_managed(_video_player.finished, _on_video_player_finished)
	add_child(_video_player)

	# 3. 无视频文字演出容器（无艺术视频时居中展示）
	_setup_placeholder_ui()

	# 4. 底部字幕浮层
	_subtitle_label = Label.new()
	_subtitle_label.name = "SubtitleLabel"
	_subtitle_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_subtitle_label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_subtitle_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_subtitle_label.add_theme_font_size_override(THEME_FONT_SIZE, SUBTITLE_FONT_SIZE)
	_subtitle_label.add_theme_color_override("font_outline_color", DesignTokens.COLOR_TEXT_OUTLINE)
	_subtitle_label.add_theme_constant_override("outline_size", SUBTITLE_OUTLINE_SIZE)
	_subtitle_label.set_anchors_and_offsets_preset(Control.PRESET_BOTTOM_WIDE)
	_subtitle_label.offset_bottom = SUBTITLE_OFFSET_BOTTOM
	_subtitle_label.offset_top = SUBTITLE_OFFSET_TOP
	add_child(_subtitle_label)

	# 5. 右上角跳过提示与进度环
	_setup_skip_ui()

	# 6. 最顶层黑屏淡入淡出遮罩
	_fade_rect = ColorRect.new()
	_fade_rect.name = "FadeOverlayRect"
	_fade_rect.color = Color.BLACK
	_fade_rect.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_fade_rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_fade_rect)

func _setup_placeholder_ui() -> void:
	_placeholder_container = VBoxContainer.new()
	_placeholder_container.name = "PlaceholderContainer"
	_placeholder_container.alignment = BoxContainer.ALIGNMENT_CENTER
	_placeholder_container.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	_placeholder_container.custom_minimum_size = PLACEHOLDER_PANEL_EXTENTS
	_placeholder_container.visible = false

	_placeholder_badge = Label.new()
	_placeholder_badge.name = "PlaceholderBadge"
	_placeholder_badge.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_placeholder_badge.text = UIIntermediary.text("ui.cutscene.placeholder_badge")
	_placeholder_badge.add_theme_font_size_override(THEME_FONT_SIZE, PLACEHOLDER_BADGE_FONT_SIZE)
	_placeholder_badge.add_theme_color_override(THEME_FONT_COLOR, DesignTokens.COLOR_ACCENT_GOLD)
	_placeholder_container.add_child(_placeholder_badge)

	_placeholder_title_label = Label.new()
	_placeholder_title_label.name = "PlaceholderTitle"
	_placeholder_title_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_placeholder_title_label.add_theme_font_size_override(THEME_FONT_SIZE, PLACEHOLDER_TITLE_FONT_SIZE)
	_placeholder_title_label.add_theme_color_override(THEME_FONT_COLOR, DesignTokens.COLOR_TEXT_PRIMARY)
	_placeholder_container.add_child(_placeholder_title_label)

	_placeholder_text_label = Label.new()
	_placeholder_text_label.name = "PlaceholderText"
	_placeholder_text_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_placeholder_text_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_placeholder_text_label.add_theme_font_size_override(THEME_FONT_SIZE, PLACEHOLDER_BODY_FONT_SIZE)
	_placeholder_text_label.add_theme_color_override(THEME_FONT_COLOR, DesignTokens.COLOR_TEXT_SECONDARY)
	_placeholder_container.add_child(_placeholder_text_label)

	_placeholder_timer_label = Label.new()
	_placeholder_timer_label.name = "PlaceholderTimer"
	_placeholder_timer_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_placeholder_timer_label.add_theme_font_size_override(THEME_FONT_SIZE, PLACEHOLDER_BADGE_FONT_SIZE)
	_placeholder_timer_label.add_theme_color_override(THEME_FONT_COLOR, DesignTokens.COLOR_TEXT_MUTED)
	_placeholder_container.add_child(_placeholder_timer_label)

	_placeholder_progress_bar = KStatusBarClass.create_bar(PROGRESS_MIN, PROGRESS_MAX, PLACEHOLDER_PROGRESS_SIZE)
	_placeholder_progress_bar.name = "PlaceholderProgress"
	_placeholder_progress_bar.show_percentage = false
	_placeholder_container.add_child(_placeholder_progress_bar)

	add_child(_placeholder_container)

func _setup_skip_ui() -> void:
	_skip_prompt_box = HBoxContainer.new()
	_skip_prompt_box.name = "SkipPromptBox"
	_skip_prompt_box.set_anchors_and_offsets_preset(Control.PRESET_TOP_RIGHT)
	_skip_prompt_box.offset_left = SKIP_BOX_OFFSET_LEFT
	_skip_prompt_box.offset_top = SKIP_BOX_OFFSET_TOP
	_skip_prompt_box.offset_right = SKIP_BOX_OFFSET_RIGHT
	_skip_prompt_box.offset_bottom = SKIP_BOX_OFFSET_BOTTOM
	_skip_prompt_box.mouse_filter = Control.MOUSE_FILTER_IGNORE

	_skip_tip_label = Label.new()
	_skip_tip_label.name = "SkipTipLabel"
	_skip_tip_label.text = UIIntermediary.text("ui.cutscene.skip_tip")
	_skip_tip_label.add_theme_font_size_override(THEME_FONT_SIZE, SKIP_TIP_FONT_SIZE)
	_skip_tip_label.add_theme_color_override(THEME_FONT_COLOR, DesignTokens.COLOR_TEXT_MUTED_DEFAULT)
	_skip_prompt_box.add_child(_skip_tip_label)

	_skip_progress_bar = KStatusBarClass.create_bar(PROGRESS_MIN, PROGRESS_MAX, SKIP_PROGRESS_SIZE)
	_skip_progress_bar.name = "SkipProgressBar"
	_skip_progress_bar.show_percentage = false
	_skip_prompt_box.add_child(_skip_progress_bar)

	add_child(_skip_prompt_box)

# ==============================================================================
# 二、播放控制与流式呈现
# ==============================================================================

## 启动播放指定的视频流或文字演出播映
func play_stream(stream: Resource, request_payload: Variant = null) -> void:
	_ensure_assembled()
	if request_payload is Dictionary:
		_current_request = (request_payload as Dictionary).duplicate()
	elif request_payload != null and request_payload.has_method("to_dict"):
		_current_request = request_payload.to_dict()
	else:
		_current_request = {}

	_is_skippable = bool(_current_request.get("skippable", true))
	_hold_threshold = float(_current_request.get("skip_hold_duration_sec", DEFAULT_SKIP_HOLD_SEC))
	_skip_prompt_box.visible = _is_skippable
	_skip_progress_bar.value = PROGRESS_MIN
	_is_holding_skip = false
	_hold_time = PROGRESS_MIN

	var custom_tip: String = str(_current_request.get("skip_prompt_text", ""))
	_skip_tip_label.text = custom_tip if not custom_tip.is_empty() else UIIntermediary.text("ui.cutscene.skip_tip")

	var audio_bus: String = str(_current_request.get("audio_bus", "BGM"))
	var volume_linear: float = float(_current_request.get("volume_linear", PROGRESS_MAX))
	var fade_in_seconds: float = float(_current_request.get("fade_in_sec", DEFAULT_FADE_SEC))
	var placeholder_duration_seconds: float = float(_current_request.get("duration_sec", DEFAULT_PLACEHOLDER_SEC))

	if stream != null and stream is VideoStream:
		_is_placeholder_mode = false
		_last_placeholder_tenths = -1
		_placeholder_container.visible = false
		_video_player.visible = true
		_video_player.stream = stream as VideoStream
		_video_player.bus = StringName(audio_bus)
		_video_player.volume_db = linear_to_db(volume_linear)
		_video_player.play()
	else:
		# 无物理视频艺术资源或启用纯文字演出标记：激活文字演出模式
		_is_placeholder_mode = true
		_placeholder_elapsed = PROGRESS_MIN
		_placeholder_duration = placeholder_duration_seconds if placeholder_duration_seconds > PROGRESS_MIN else DEFAULT_PLACEHOLDER_SEC
		_last_placeholder_tenths = 0
		_video_player.visible = false
		_placeholder_container.visible = true

		var title_text: String = str(_current_request.get("placeholder_title", _current_request.get("cutscene_id", "")))
		var body_text: String = str(_current_request.get("placeholder_text", ""))
		_placeholder_title_label.text = title_text
		_placeholder_text_label.text = body_text
		_placeholder_timer_label.text = "%.1fs / %.1fs" % [PROGRESS_MIN, _placeholder_duration]
		_placeholder_progress_bar.value = PROGRESS_MIN

	visible = true
	_fade_in(fade_in_seconds)

## 停止播放并淡出退出
func stop_and_dismiss(fade_out_seconds: float = DEFAULT_FADE_SEC) -> void:
	_is_placeholder_mode = false
	_fade_out(fade_out_seconds, func():
		if _video_player != null and _video_player.is_playing():
			_video_player.stop()
		visible = false
	)

func _fade_in(duration: float) -> void:
	if _fade_rect == null:
		return
	if not is_inside_tree():
		_fade_rect.color.a = PROGRESS_MIN
		return
	_fade_rect.color.a = PROGRESS_MAX
	var tween := create_tween()
	if tween != null:
		tween.tween_property(_fade_rect, "color:a", PROGRESS_MIN, maxf(MIN_FADE_DURATION_SEC, duration))

func _fade_out(duration: float, on_finished: Callable = Callable()) -> void:
	if _fade_rect == null or not is_inside_tree():
		if on_finished.is_valid():
			on_finished.call()
		return
	var tween := create_tween()
	if tween != null:
		tween.tween_property(_fade_rect, "color:a", PROGRESS_MAX, maxf(MIN_FADE_DURATION_SEC, duration))
		if on_finished.is_valid():
			connect_managed(tween.finished, on_finished)
	elif on_finished.is_valid():
		on_finished.call()

func _on_video_player_finished() -> void:
	playback_finished.emit()

# ==============================================================================
# 三、快照驱动与跳过输入互锁
# ==============================================================================

## 单向快照注入（更新字幕与进度）
func apply_snapshot(state: Variant) -> void:
	if state == null:
		return
	var subtitle_text := ""
	if state is Dictionary:
		var state_payload := state as Dictionary
		subtitle_text = str(state_payload.get("active_subtitle_text", state_payload.get("subtitle", "")))
	elif "active_subtitle_text" in state:
		subtitle_text = str(state.active_subtitle_text)
	elif "subtitle" in state:
		subtitle_text = str(state.subtitle)

	if _subtitle_label != null:
		_subtitle_label.text = subtitle_text

func _process(delta: float) -> void:
	if not visible:
		return

	# 无视频文字演出计时驱动（无物理视频时自动推进并触发完结）
	if _is_placeholder_mode:
		_placeholder_elapsed += delta
		var current_tenths: int = int(floor(_placeholder_elapsed * TENTHS_MULTIPLIER))
		if current_tenths != _last_placeholder_tenths:
			_last_placeholder_tenths = current_tenths
			_placeholder_timer_label.text = "%.1fs / %.1fs" % [_placeholder_elapsed, _placeholder_duration]
		_placeholder_progress_bar.value = clampf(_placeholder_elapsed / maxf(MIN_DURATION_EPSILON, _placeholder_duration), PROGRESS_MIN, PROGRESS_MAX)
		if _placeholder_elapsed >= _placeholder_duration:
			_is_placeholder_mode = false
			playback_finished.emit()

	# 长按跳过进度计算
	if _is_holding_skip:
		_hold_time += delta
		var ratio: float = clampf(_hold_time / maxf(MIN_DURATION_EPSILON, _hold_threshold), PROGRESS_MIN, PROGRESS_MAX)
		_skip_progress_bar.value = ratio
		if _hold_time >= _hold_threshold:
			_is_holding_skip = false
			_hold_time = PROGRESS_MIN
			_skip_progress_bar.value = PROGRESS_MIN
			_is_placeholder_mode = false
			skip_requested.emit()
	else:
		if _hold_time > PROGRESS_MIN:
			_hold_time = maxf(PROGRESS_MIN, _hold_time - delta * SKIP_DECAY_RATE)
			_skip_progress_bar.value = _hold_time / maxf(MIN_DURATION_EPSILON, _hold_threshold)

func _gui_input(event: InputEvent) -> void:
	if not _is_skippable:
		return

	if event is InputEventKey:
		var key_event := event as InputEventKey
		if key_event.keycode == KEY_ESCAPE or key_event.keycode == KEY_SPACE:
			if key_event.pressed:
				_is_holding_skip = true
			else:
				_is_holding_skip = false
