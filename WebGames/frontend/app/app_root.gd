# ==============================================================================
# 模块归属: 前端核心层 (Frontend · Application Scene Root)
# 文件路径: res://frontend/app/app_root.gd
# 架构定位: Scene Tree Root Controller & Desktop Quit Interceptor
# 依赖与触发: 上游: project.godot 主入口场景 | 下游: AppBootstrap, GameLifecycleService, NavManager
# 职责说明: 挂载于 project.godot 入口场景，管理 6 层 CanvasLayer 视口容器并拦截桌面窗口关闭以执行优雅存盘停机。
# 退出语义与设计依据: 主场景根节点分层隔离与窗口关闭优雅停机契约
# ==============================================================================

## AppRoot：应用主场景根控制器与 6 层视口容器宿主
class_name AppRoot
extends Control

var background_layer: CanvasLayer = null
var screen_layer: CanvasLayer = null
var hud_layer: CanvasLayer = null
var modal_layer: CanvasLayer = null
var overlay_layer: CanvasLayer = null
var debug_layer: CanvasLayer = null

var screen_container: Control = null
var modal_container: Control = null
var overlay_container: Control = null
var debug_container: Control = null
var toast_layer: ToastLayer = null
var loading_overlay: LoadingOverlay = null

var ui_audio_sink: UIAudioSink = null
var recovery_overlay: ConnectionRecoveryOverlay = null
var tutorial_overlay: TutorialOverlay = null
var debug_console: DeveloperDebugConsole = null

func _resolve_scene_layers() -> void:
	if background_layer == null:
		background_layer = get_node_or_null("BackgroundLayer") as CanvasLayer
	if screen_layer == null:
		screen_layer = get_node_or_null("ScreenLayer") as CanvasLayer
	if hud_layer == null:
		hud_layer = get_node_or_null("HUDLayer") as CanvasLayer
	if modal_layer == null:
		modal_layer = get_node_or_null("ModalLayer") as CanvasLayer
	if overlay_layer == null:
		overlay_layer = get_node_or_null("OverlayLayer") as CanvasLayer
	if debug_layer == null:
		debug_layer = get_node_or_null("DebugLayer") as CanvasLayer
	if screen_container == null:
		screen_container = get_node_or_null("ScreenLayer/ScreenContainer") as Control
	if modal_container == null:
		modal_container = get_node_or_null("ModalLayer/ModalContainer") as Control
	if overlay_container == null:
		overlay_container = get_node_or_null("OverlayLayer/OverlayContainer") as Control
	if debug_container == null:
		debug_container = get_node_or_null("DebugLayer/DebugContainer") as Control
	if toast_layer == null:
		toast_layer = get_node_or_null("OverlayLayer/ToastLayer") as ToastLayer
	if loading_overlay == null:
		loading_overlay = get_node_or_null("OverlayLayer/LoadingOverlay") as LoadingOverlay

func _ready() -> void:
	_resolve_scene_layers()
	# 禁用引擎自动直接退出，确保窗口关闭时先经领域层完成会话存盘与控制租约释放
	if get_tree() != null:
		get_tree().set_auto_accept_quit(false)
	AppBootstrap.bootstrap(self)

func _exit_tree() -> void:
	if recovery_overlay != null and is_instance_valid(recovery_overlay):
		if recovery_overlay.retry_requested.is_connected(_on_recovery_retry_requested):
			recovery_overlay.retry_requested.disconnect(_on_recovery_retry_requested)
		if recovery_overlay.return_to_login_requested.is_connected(_on_recovery_return_login_requested):
			recovery_overlay.return_to_login_requested.disconnect(_on_recovery_return_login_requested)

## 幂等连接全局覆盖层重连与返回登录信号
func wire_shell_overlays() -> void:
	if recovery_overlay == null:
		return
	if not recovery_overlay.retry_requested.is_connected(_on_recovery_retry_requested):
		recovery_overlay.retry_requested.connect(_on_recovery_retry_requested)
	if not recovery_overlay.return_to_login_requested.is_connected(_on_recovery_return_login_requested):
		recovery_overlay.return_to_login_requested.connect(_on_recovery_return_login_requested)

func _on_recovery_retry_requested() -> void:
	var lifecycle := AppLifecycleFSM.get_instance()
	lifecycle.transition_to(AppLifecycleFSM.AppState.RECOVERING)
	if recovery_overlay != null:
		recovery_overlay.hide_recovery()
	var current_state := AppLifecycleFSM.AppState.IN_GAME
	if WorldSessionRuntimeService.get_active_session_token().is_empty():
		current_state = AppLifecycleFSM.AppState.AUTHENTICATING
	lifecycle.transition_to(current_state)

func _on_recovery_return_login_requested() -> void:
	if recovery_overlay != null:
		recovery_overlay.hide_recovery()
	AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.AUTHENTICATING)
	NavManager.get_instance().pop_to_root("account_home")

func _notification(notification_type: int) -> void:
	if notification_type == NOTIFICATION_WM_CLOSE_REQUEST:
		_handle_desktop_close_request()

func _handle_desktop_close_request() -> void:
	var shutdown_request := GameShutdownDTO.Request.new()
	shutdown_request.exit_reason = GameLifecycleModel.ExitReason.WINDOW_CLOSE_REQUEST
	shutdown_request.session_token = WorldSessionRuntimeService.get_active_session_token()
	shutdown_request.account_id = WorldSessionRuntimeService.get_active_account_id()
	shutdown_request.target_save_slot = WorldSessionRuntimeService.get_active_slot_id()
	shutdown_request.save_before_quit = not shutdown_request.target_save_slot.is_empty()
	GameLifecycleService.execute_graceful_shutdown(shutdown_request)
	HumanControlLeaseManager.release_lease()
	NavManager.get_instance().clear_stack()
	AppLifecycleFSM.get_instance().reset()
	if get_tree() != null:
		get_tree().quit()
