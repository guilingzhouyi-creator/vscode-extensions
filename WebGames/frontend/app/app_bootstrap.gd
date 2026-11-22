# ==============================================================================
# 模块归属: 前端核心层 (Frontend · App Lifecycle & Bootstrap)
# 文件路径: res://frontend/app/app_bootstrap.gd
# 架构定位: Application Bootstrap & Infrastructure Wiring Facade
# 依赖与触发: 上游: AppRoot._ready() | 下游: NavManager, AppLifecycleFSM, ServiceLocator, UI 管理器
# 职责说明: 应用启动装配：初始化导航器、基础设施服务容器、全局主题并推入默认入口视图。
# 退出语义与设计依据: 单例惰性装配与重复引导幂等保护契约
# ==============================================================================

## AppBootstrap：前端应用骨架与基础设施装配器
class_name AppBootstrap
extends RefCounted

const UIAudioSinkClass = preload("res://frontend/ui_infrastructure/ui_audio_sink.gd")
const ConnectionRecoveryOverlayClass = preload("res://frontend/presentation/common/connection_recovery_overlay.gd")
const TutorialOverlayClass = preload("res://frontend/presentation/common/tutorial_overlay.gd")
const DeveloperDebugConsoleClass = preload("res://frontend/systems/developer_debug_console.gd")

## 引导幂等守卫：重复引导时跳过生命周期推进与默认入口压栈，避免状态机重入
static var _is_bootstrapped: bool = false

## 测试专用复位：允许无头集成测试重复挂载 app_root.tscn 验证冷启动路径
static func reset_for_tests() -> void:
	_is_bootstrapped = false
	CutsceneEventBridge.reset_for_tests()

## 应用骨架装配（幂等：重复调用仅幂等重绑导航根与 UI 基础设施，不重跑生命周期/入口压栈）
static func bootstrap(app_root: AppRoot) -> void:
	# 1. 绑定分层导航器（幂等重绑）
	var navigation_manager := NavManager.get_instance()
	navigation_manager.bind_root(app_root)

	# 2. 初始化 UI 基础设施管理器（幂等重绑）
	if app_root != null:
		if app_root.modal_layer != null and app_root.modal_container != null:
			ModalManager.get_instance().bind_layer(app_root.modal_layer, app_root.modal_container)
			DrawerManager.get_instance().bind_layer(app_root.modal_layer, app_root.modal_container)
		if app_root.overlay_layer != null and app_root.overlay_container != null:
			TooltipManager.get_instance().bind_layer(app_root.overlay_layer, app_root.overlay_container)
			ContextMenuManager.get_instance().bind_layer(app_root.overlay_layer, app_root.overlay_container)
		if app_root.overlay_container != null:
			CutsceneEventBridge.get_instance().attach_host(app_root.overlay_container)
			if app_root.recovery_overlay == null:
				var recovery_node := ConnectionRecoveryOverlayClass.new()
				recovery_node.name = "ConnectionRecoveryOverlay"
				app_root.overlay_container.add_child(recovery_node)
				app_root.recovery_overlay = recovery_node
			if app_root.tutorial_overlay == null:
				var tutorial_node := TutorialOverlayClass.new()
				tutorial_node.name = "TutorialOverlay"
				app_root.overlay_container.add_child(tutorial_node)
				app_root.tutorial_overlay = tutorial_node
		if app_root.debug_container != null and app_root.debug_console == null:
			var console_node := DeveloperDebugConsoleClass.new()
			console_node.name = "DeveloperDebugConsole"
			app_root.debug_container.add_child(console_node)
			app_root.debug_console = console_node
		if app_root.ui_audio_sink == null:
			var sink_node := UIAudioSinkClass.new()
			sink_node.name = "UIAudioSink"
			app_root.add_child(sink_node)
			app_root.ui_audio_sink = sink_node
		app_root.wire_shell_overlays()

	# 无层级绑定依赖的管理器仅需 get_instance() 惰性初始化（幂等）
	RedDotTreeManager.get_instance()
	FocusInputManager.get_instance()
	UIAudioBridge.get_instance()

	# 已完成首次引导则保留上述幂等重绑，跳过后续生命周期驱动与默认入口压栈
	if _is_bootstrapped:
		return
	_is_bootstrapped = true

	# 3. 初始化服务容器并驱动应用生命周期状态机（版本握手确认后再推入鉴权入口）
	var services := ServiceLocator.get_instance()
	var theme_manager := ThemeManager.get_instance()
	if app_root != null:
		app_root.theme = theme_manager.theme
	_drive_lifecycle_boot(services, navigation_manager)

## 启动态推进：BOOT → INITIALIZING →（版本握手回调确认）→ AUTHENTICATING + 推入默认入口视图
static func _drive_lifecycle_boot(services: ServiceContainer, navigation_manager: NavManager = null) -> void:
	var lifecycle := AppLifecycleFSM.get_instance()
	lifecycle.transition_to(AppLifecycleFSM.AppState.INITIALIZING)
	var version_service: Variant = services.version()
	if version_service == null:
		lifecycle.transition_to(AppLifecycleFSM.AppState.ERROR)
		if navigation_manager != null:
			navigation_manager.push_screen("app_error", {
				"error_code": "ERR_SERVICE_UNAVAILABLE",
				"recoverable": false
			})
		return
	version_service.check_version_async(func(version_response: Dictionary) -> void:
		if bool(version_response.get("compatible", false)):
			lifecycle.transition_to(AppLifecycleFSM.AppState.AUTHENTICATING)
			if navigation_manager != null:
				navigation_manager.push_screen("account_entry")
		else:
			lifecycle.transition_to(AppLifecycleFSM.AppState.ERROR)
			if navigation_manager != null:
				navigation_manager.push_screen("app_error", {
					"error_code": str(version_response.get("error_code", "ERR_VERSION_INCOMPATIBLE")),
					"message": str(version_response.get("message", "")),
					"recoverable": false
				})
	)
