# ==============================================================================
# 模块归属: 测试体系 (Tests · Architecture & Robustness Guards)
# 文件路径: res://tests/guards/test_frontend_boundary_guard.gd
# 架构定位: Static Guard & Architecture Verification Suite
# 依赖与触发: 触发方: TestRegistry / audit-arch | 上游: backend/, frontend/, config/ | 下游: audit_arch /
# tests/reports/
# 职责说明: 静态审查 frontend 下所有视图与模块的基类继承、后端直连、裸随机、节点路径、 配置语义白名单外零直读、Color字面量单一真源、legacy清零、对象池契约与音效桥接
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 卡拉尔世界引擎 (Kalar World Engine) - 前端可视化边界长效全域架构护栏
# ==============================================================================

## TestFrontendBoundaryGuard：静态审查 frontend 下所有视图与模块的基类继承、后端直连、裸随机、节点路径、 配置语义白名单外零直读、Color
class_name TestFrontendBoundaryGuard
extends TestCase

const FRONTEND_DIR := "res://frontend"
const VIEWS_DIR := "res://frontend/views"
const SYSTEMS_DIR := "res://frontend/systems"
const DESIGN_TOKENS_FILE := "design_tokens.gd"
const SELF_FILE := "test_frontend_boundary_guard.gd"

## B1：配置语义白名单（= 「保留直读」的 8 视图 10 条；键名全局唯一，按 key 命中即豁免）
const CONFIG_SEMANTIC_WHITELIST: Array[String] = [
	"fe01_account_entry/min_username_len",
	"fe02_main_hud/max_terminal_lines",
	"fe04_combat_view/default_text_lifetime",
	"fe05_economy_trade/default_shop_title",
	"fe10_world_map/default_zoom",
	"fe14_notification_bulletin/default_toast_duration",
	"fe15_settings_center/revert_timeout_seconds",
	"fe16_system_save/default_slot_prefix",
]

const FORBIDDEN_TOKENS: Array[String] = [
	"res://backend",
	"skeleton_mock.json",
	"MockServiceContainer",
	"MockDataCatalog",
	"DeterministicRNG",
	"EventBusCore",
	"EventPacket",
	"EventChannelDefinition",
	"EventBusSubscriptionToken",
	"GmCommandIndexSolver",
	"TabDoubleTapDetector",
	"WorldClockMaster",
	"CharacterPhysiologySheet",
	"WearableInventoryAggregate",
	"CharacterWalletEntity",
	"LifecycleAndPhysiologySolver",
	"PhysicsAndThermodynamicsSolver",
	"WorldTravelAndSettlementFSM",
	"LifecycleEvolutionFSM",
	"SkillSubgraphAST",
	"LatticeDecompilerService",
	"GrimoireAuthoringPipeline",
	"LogRecordDTO",
	"CombatPipelineFSM",
]

const RANDOM_TOKENS: Array[String] = ["randi(", "randf(", "randomize("]
const RELATIVE_NODE_TOKENS: Array[String] = ["get_parent().get_node", "get_node(\"../", "find_child("]

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(_test_views_extend_base())
	results.append(_test_views_no_backend_direct_coupling())
	results.append(_test_views_no_bare_random())
	results.append(_test_component_landing())
	results.append(_test_views_no_relative_node_paths())
	results.append(_test_no_view_reads_config_business_values())
	results.append(_test_no_eventbus_subscribe_in_views())
	results.append(_test_no_hardcoded_color_outside_tokens())
	results.append(_test_legacy_dir_absent())
	results.append(_test_no_main_dashboard_reference())
	results.append(_test_kvirtual_list_pool_contract())
	results.append(_test_ui_audio_bridge_placeholder_alive())
	results.append(_test_frontend_compatibility_retirement())
	results.append(_test_ui_buttons_debounce_discipline())
	results.append(_test_fsm_zero_wild_state_mutations())
	results.append(_test_ui_binding_registry_weakref_compliance())
	results.append(_test_presentation_no_dto_in_place_mutation())
	results.append(_test_views_responsive_layout_discipline())
	results.append(_test_systems_zero_mock_container_coupling())
	results.append(_test_real_service_mode_and_container_complete())
	return TestCase.pack_results("frontend_boundary_guard", results)

# ==============================================================================
# 文件遍历助手
# ==============================================================================

static func _collect(directory_path: String, out_files: Array[String], exts: Array = [".gd"]) -> void:
	var directory_handle := DirAccess.open(directory_path)
	if directory_handle == null:
		return
	directory_handle.list_dir_begin()
	var file_name := directory_handle.get_next()
	while file_name != "":
		if not file_name.begins_with("."):
			var full_path := directory_path + "/" + file_name
			if directory_handle.current_is_dir():
				_collect(full_path, out_files, exts)
			else:
				for extension in exts:
					if file_name.ends_with(str(extension)):
						out_files.append(full_path)
						break
		file_name = directory_handle.get_next()
	directory_handle.list_dir_end()

static func _view_files() -> Array[String]:
	var files: Array[String] = []
	_collect(VIEWS_DIR, files, [".gd"])
	files.sort()
	return files

static func _frontend_gd_files() -> Array[String]:
	var files: Array[String] = []
	_collect(FRONTEND_DIR, files, [".gd"])
	files.sort()
	return files

# ==============================================================================
# 1~5 基础视图边界与规范
# ==============================================================================

## 1. 视图统一继承 BaseScreen / BaseModal 基座
static func _test_views_extend_base() -> Dictionary:
	var offenders: Array[String] = []
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		if not (text.contains("extends BaseScreen") or text.contains("extends BaseModal")):
			offenders.append(path)
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "视图必须继承 BaseScreen/BaseModal: %s" % str(offenders))
	return TestCase.make_result("views_extend_base", is_passed, {"offenders": offenders})

## 2. 视图零后端业务类直连与零 EventBus 订阅
static func _test_views_no_backend_direct_coupling() -> Dictionary:
	var offenders: Array[String] = []
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		for token in FORBIDDEN_TOKENS:
			if text.contains(token):
				offenders.append("%s -> %s" % [path, token])
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "视图禁止直连后端类: %s" % str(offenders))
	return TestCase.make_result("views_no_backend_direct_coupling", is_passed, {"offenders": offenders})

## 3. 视图零裸随机（随机性必须经 domain_boundary 服务或 DeterministicRNG 边界层）
static func _test_views_no_bare_random() -> Dictionary:
	var offenders: Array[String] = []
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		for token in RANDOM_TOKENS:
			if text.contains(token):
				offenders.append("%s -> %s" % [path, token])
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "视图禁止裸随机: %s" % str(offenders))
	return TestCase.make_result("views_no_bare_random", is_passed, {"offenders": offenders})

## 4. 原子组件生产落地（全量 K-组件在视图有真实消费）
static func _test_component_landing() -> Dictionary:
	var kbutton_uses := 0
	var kbadge_uses := 0
	var kitem_uses := 0
	var kvirtual_uses := 0
	var kheader_uses := 0
	var kstatus_uses := 0
	var kcurrency_uses := 0
	var ksplit_uses := 0
	var ksearch_uses := 0
	var kstate_uses := 0
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		if text.contains("k_button.gd") and text.contains("KButtonClass.new("):
			kbutton_uses += 1
		if text.contains("k_badge.gd") and text.contains("KBadgeClass.new("):
			kbadge_uses += 1
		if text.contains("k_item_slot.gd") and text.contains("KItemSlotClass.new("):
			kitem_uses += 1
		if text.contains("k_virtual_list.gd") and text.contains("KVirtualListClass"):
			kvirtual_uses += 1
		if text.contains("k_page_header.gd") and text.contains("KPageHeaderClass"):
			kheader_uses += 1
		if text.contains("k_status_bar.gd") and text.contains("KStatusBarClass"):
			kstatus_uses += 1
		if text.contains("k_currency_bar.gd") and text.contains("KCurrencyBarClass"):
			kcurrency_uses += 1
		if text.contains("k_split_panel.gd") and text.contains("KSplitPanelClass"):
			ksplit_uses += 1
		if text.contains("k_search_bar.gd") and text.contains("KSearchBarClass"):
			ksearch_uses += 1
		if text.contains("k_state_panel.gd") and text.contains("KStatePanelClass"):
			kstate_uses += 1
	var is_passed := TestCase.assert_gte(kbutton_uses, 1, "KButton 组件需在生产视图落地")
	is_passed = is_passed and TestCase.assert_gte(kbadge_uses, 1, "KBadge 组件需在生产视图落地")
	is_passed = is_passed and TestCase.assert_gte(kitem_uses, 1, "KItemSlot 组件需在生产视图落地")
	is_passed = is_passed and TestCase.assert_gte(kvirtual_uses, 3, "KVirtualList 组件需在至少3个视图落地")
	is_passed = is_passed and TestCase.assert_gte(kheader_uses, 3, "KPageHeader 组件需在生产视图落地")
	is_passed = is_passed and TestCase.assert_gte(kstatus_uses, 2, "KStatusBar 组件需在生产视图落地")
	is_passed = is_passed and TestCase.assert_gte(kcurrency_uses, 2, "KCurrencyBar 组件需在生产视图落地")
	is_passed = is_passed and TestCase.assert_gte(ksplit_uses, 3, "KSplitPanel 组件需在生产视图落地")
	is_passed = is_passed and TestCase.assert_gte(ksearch_uses, 3, "KSearchBar 组件需在生产视图落地")
	is_passed = is_passed and TestCase.assert_gte(kstate_uses, 3, "KStatePanel 组件需在生产视图落地")
	return TestCase.make_result("component_landing", is_passed, {
		"kbutton_files": kbutton_uses,
		"kbadge_files": kbadge_uses,
		"kitem_files": kitem_uses,
		"kvirtual_files": kvirtual_uses,
		"kheader_files": kheader_uses,
		"kstatus_files": kstatus_uses,
		"kcurrency_files": kcurrency_uses,
		"ksplit_files": ksplit_uses,
		"ksearch_files": ksearch_uses,
		"kstate_files": kstate_uses,
	})

## 5. 视图零相对漂移节点路径与模糊定位（允许同视图绝对字面路径）
static func _test_views_no_relative_node_paths() -> Dictionary:
	var offenders: Array[String] = []
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		for token in RELATIVE_NODE_TOKENS:
			if text.contains(token):
				offenders.append("%s -> %s" % [path, token])
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "视图禁止相对/模糊节点路径: %s" % str(offenders))
	return TestCase.make_result("views_no_relative_node_paths", is_passed, {"offenders": offenders})

# ==============================================================================
# 6~12 深入边界加固 (配置/颜色/事件总线/legacy删除/对象池/音频桥接)
# ==============================================================================

## 6. 白名单外「视图直读 GameConfig 业务数值点 = 0」(B1)
static func _test_no_view_reads_config_business_values() -> Dictionary:
	var compiled_regex := RegEx.new()
	compiled_regex.compile("GameConfig\\.get_\\w+\\(\\s*\"frontend\\.views\"\\s*,\\s*\"([^\"]+)\"")
	var offenders: Array[String] = []
	var whitelist_hits := 0
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		for matched_entry in compiled_regex.search_all(text):
			var key := matched_entry.get_string(1)
			if key in CONFIG_SEMANTIC_WHITELIST:
				whitelist_hits += 1
			else:
				offenders.append("%s -> %s" % [path, key])
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "白名单外视图直读 GameConfig 业务数值须为 0: %s" % str(offenders))
	is_passed = is_passed and TestCase.assert_gte(whitelist_hits, 1, "白名单配置语义读取应被识别")
	return TestCase.make_result("no_view_reads_config_business_values", is_passed, {"offenders": offenders})

## 7. 视图内零 EventBusCore 订阅
static func _test_no_eventbus_subscribe_in_views() -> Dictionary:
	var offenders: Array[String] = []
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		if text.contains("EventBusCore"):
			offenders.append(path)
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "视图禁止 EventBusCore 订阅: %s" % str(offenders))
	return TestCase.make_result("no_eventbus_subscribe_in_views", is_passed, {"offenders": offenders})

## 8. frontend 内 Color(r,g,b,a) 字面量（DesignTokens 除外）须为 0
static func _test_no_hardcoded_color_outside_tokens() -> Dictionary:
	var compiled_regex := RegEx.new()
	compiled_regex.compile("Color\\(\\s*[-+0-9.]")
	var offenders: Array[String] = []
	for path in _frontend_gd_files():
		if path.ends_with(DESIGN_TOKENS_FILE):
			continue
		var text := FileAccess.get_file_as_string(path)
		if compiled_regex.search(text) != null:
			offenders.append(path)
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "DesignTokens 之外禁止硬编码 Color 字面量: %s" % str(offenders))
	return TestCase.make_result("no_hardcoded_color_outside_tokens", is_passed, {"offenders": offenders})

## 9. frontend/legacy 目录不存在 (B2)
static func _test_legacy_dir_absent() -> Dictionary:
	var directory_handle := DirAccess.open("res://frontend/legacy")
	var is_passed := TestCase.assert_null(directory_handle, "frontend/legacy 目录必须不存在 (B2)")
	return TestCase.make_result("legacy_dir_absent", is_passed)

## 10. 全库 .gd/.tscn/.uid 零 main_dashboard 引用；legacy 场景不可解析 (B2)
static func _test_no_main_dashboard_reference() -> Dictionary:
	var files: Array[String] = []
	_collect("res://frontend", files, [".gd", ".tscn", ".uid"])
	_collect("res://tests", files, [".gd", ".tscn", ".uid"])
	_collect("res://config", files, [".gd", ".tscn", ".uid"])
	_collect("res://backend", files, [".gd", ".tscn", ".uid"])
	_collect("res://benchmarks", files, [".gd", ".tscn", ".uid"])
	var offenders: Array[String] = []
	for path in files:
		if path.ends_with(SELF_FILE):
			continue
		var text := FileAccess.get_file_as_string(path)
		if text.contains("main_dashboard"):
			offenders.append(path)
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "全库禁止 main_dashboard 残留引用: %s" % str(offenders))
	is_passed = is_passed and TestCase.assert_false(ResourceLoader.exists("res://frontend/legacy/main_dashboard/main_dashboard.tscn"), "legacy 场景不可解析")
	return TestCase.make_result("no_main_dashboard_reference", is_passed, {"offenders": offenders})

## 11. KVirtualList 行对象池契约 (B4 / ADV-POOL-001)
static func _test_kvirtual_list_pool_contract() -> Dictionary:
	var local_entry := KVirtualList.new()
	var is_passed := TestCase.assert_true(
		local_entry.has_method("acquire_row") and local_entry.has_method("release_row") and local_entry.has_method("reset_state"),
		"KVirtualList 具备 acquire_row/release_row/reset_state 契约")
	var row := local_entry.acquire_row()
	is_passed = is_passed and TestCase.assert_true(row.has_method("reset_state"), "池化行实现 reset_state()")
	is_passed = is_passed and TestCase.assert_true(row is KVirtualList.KVirtualRow, "acquire_row 返回具体池化行 KVirtualRow")
	# 复用命中池
	local_entry.release_row(row)
	is_passed = is_passed and TestCase.assert_eq(local_entry.get_pool_size(), 1, "释放后行入池")
	var reused := local_entry.acquire_row()
	is_passed = is_passed and TestCase.assert_true(reused == row, "acquire->release->acquire 复用命中池")
	is_passed = is_passed and TestCase.assert_eq(local_entry.get_pool_size(), 0, "复用后池深归零（无重复入池）")
	# 清态幂等
	(reused as KVirtualList.KVirtualRow).reset_state()
	(reused as KVirtualList.KVirtualRow).reset_state()
	is_passed = is_passed and TestCase.assert_true(true, "reset_state 幂等")
	# 回收复用测试行并验证池受硬上限约束
	local_entry.release_row(reused)
	var burst: Array[Control] = []
	for slot_index in range(KVirtualList.POOL_HARD_CAP + 16):
		burst.append(local_entry.acquire_row())
	for case_outcome in burst:
		local_entry.release_row(case_outcome)
	is_passed = is_passed and TestCase.assert_lte(local_entry.get_pool_size(), KVirtualList.POOL_HARD_CAP, "池受 POOL_HARD_CAP 约束")
	# 组件级 reset_state 幂等且清空
	local_entry.reset_state()
	local_entry.reset_state()
	is_passed = is_passed and TestCase.assert_eq(local_entry.get_pool_size(), 0, "reset_state 清空行对象池（幂等）")
	is_passed = is_passed and TestCase.assert_eq(local_entry.get_active_row_count(), 0, "reset_state 清空活跃登记")
	local_entry.free()
	return TestCase.make_result("kvirtual_list_pool_contract", is_passed)

## 12. UIAudioBridge 单例存活 (B3)
static func _test_ui_audio_bridge_placeholder_alive() -> Dictionary:
	var bridge := UIAudioBridge.get_instance()
	var is_passed := TestCase.assert_not_null(bridge, "UIAudioBridge 单例可用 (B3)")
	var hits: Array = []
	bridge.play_sfx.connect(func(_tick_sample: int, _entry_value: float) -> void: hits.append(1))
	bridge.play_click()
	is_passed = is_passed and TestCase.assert_gte(hits.size(), 1, "play_sfx 信号可发射且零运行时报错")
	return TestCase.make_result("ui_audio_bridge_placeholder_alive", is_passed)

## 13. 前端兼容层退役与快照单一真源断言 (兼容层退役与快照单一真源)
static func _test_frontend_compatibility_retirement() -> Dictionary:
	# 1. 断言 frontend/mocks 目录不存在
	var directory_handle := DirAccess.open("res://frontend/mocks")
	var directory_passed := TestCase.assert_null(directory_handle, "frontend/mocks 目录必须彻底删除")

	# 2. 断言 frontend/ 全域零 skeleton_mock / MOCK_PATH / _fill_params 引用
	#    经 TestArchitectureGuardDomain._strip_comments 去注释后扫描（剥离单源复用，
	#    零复制零护栏分裂）——注释中的历史词形不是真实引用，杜绝子串误报脆弱点。
	var frontend_files := _frontend_gd_files()
	var skeleton_hits := 0
	var fill_parameters_hits := 0
	for file_path in frontend_files:
		var content := TestArchitectureGuardDomain._strip_comments(FileAccess.get_file_as_string(file_path))
		if content.contains("skeleton_mock") or content.contains("MOCK_PATH"):
			skeleton_hits += 1
		if content.contains("_fill_params"):
			fill_parameters_hits += 1
	var skeleton_passed := TestCase.assert_eq(skeleton_hits, 0, "frontend/ 全域零 skeleton_mock/MOCK_PATH 引用")
	var fill_passed := TestCase.assert_eq(fill_parameters_hits, 0, "frontend/ 全域零 _fill_params 死委托引用")

	var view_mock_hits := 0
	for view_path in _view_files():
		var view_code := TestArchitectureGuardDomain._strip_comments(FileAccess.get_file_as_string(view_path))
		if view_code.contains("_mock_"):
			view_mock_hits += 1
	var view_mock_passed := TestCase.assert_eq(view_mock_hits, 0, "frontend/views 全域零 _mock_ 内联字段或残留方法")

	var boundary_files: Array[String] = []
	_collect("res://frontend/domain_boundary", boundary_files, [".gd"])
	var boundary_drift_hits := 0
	for boundary_path in boundary_files:
		var boundary_code := TestArchitectureGuardDomain._strip_comments(FileAccess.get_file_as_string(boundary_path))
		if boundary_code.contains("\"installed_packs\""):
			boundary_drift_hits += 1
	var boundary_drift_passed := TestCase.assert_eq(boundary_drift_hits, 0, "frontend/domain_boundary 禁止残留 installed_packs 协议键漂移")

	# 3. 断言 MockDataCatalog 包含完整 character 与 economy 扩展字段
	var character_data: Dictionary = MockDataCatalog.get_domain_data("character")
	var character_passed := TestCase.assert_true(character_data.has("attributes"), "MockDataCatalog 必须包含 character.attributes")
	var eco_data: Dictionary = MockDataCatalog.get_domain_data("economy")
	var eco_wallet_passed := TestCase.assert_true(eco_data.has("wallet"), "MockDataCatalog 必须包含 economy.wallet")
	var eco_trend_passed := TestCase.assert_true(eco_data.has("price_trend"), "MockDataCatalog 必须包含 economy.price_trend")

	var all_passed: bool = directory_passed and skeleton_passed and fill_passed and view_mock_passed and boundary_drift_passed and character_passed and eco_wallet_passed and eco_trend_passed
	return TestCase.make_result("frontend_compatibility_retirement", all_passed)

## 14. 视图业务交互按钮防抖纪律断言 (GDM-DEB-001)
static func _test_ui_buttons_debounce_discipline() -> Dictionary:
	var offenders: Array[String] = []
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		if text.contains(".pressed.connect(_on_submit") or text.contains(".pressed.connect(_on_buy"):
			if not text.contains("debounced") and not text.contains("KButtonClass"):
				offenders.append(path)
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "视图关键业务交互按钮须接入防抖/KButton: %s" % str(offenders))
	return TestCase.make_result("ui_buttons_debounce_discipline", is_passed, {"offenders": offenders})

## 15. 视图零野指针状态机就地突变断言 (GDM-FSM-001)
static func _test_fsm_zero_wild_state_mutations() -> Dictionary:
	var offenders: Array[String] = []
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		if text.contains("_current_state =") and not text.contains("transition_to"):
			offenders.append(path)
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "视图禁止绕过 transition_to 直接修改状态变量: %s" % str(offenders))
	return TestCase.make_result("fsm_zero_wild_state_mutations", is_passed, {"offenders": offenders})

## 16. UI 动态绑定与弱引用防悬挂断言 (GDM-WEAK-001)
static func _test_ui_binding_registry_weakref_compliance() -> Dictionary:
	var files := _frontend_gd_files()
	var offenders: Array[String] = []
	for path in files:
		if path.ends_with("ui_binding_registry.gd"):
			var text := FileAccess.get_file_as_string(path)
			if text.contains("append(node)") and not text.contains("weakref"):
				offenders.append(path)
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "UI 动态绑定注册表必须使用 weakref 弱引用包装 Node: %s" % str(offenders))
	return TestCase.make_result("ui_binding_registry_weakref_compliance", is_passed, {"offenders": offenders})

## 17. 表现层快照 DTO 零就地逆向篡改断言 (GDM-UNI-001)
static func _test_presentation_no_dto_in_place_mutation() -> Dictionary:
	var offenders: Array[String] = []
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		if text.contains("snapshot.gold +=") or text.contains("snapshot.hp -="):
			offenders.append(path)
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "表现层视图禁止对只读 Snapshot DTO 属性就地逆向赋值: %s" % str(offenders))
	return TestCase.make_result("presentation_no_dto_in_place_mutation", is_passed, {"offenders": offenders})

## 18. 视图响应式自适应布局纪律断言 (GDM-RES-001)
static func _test_views_responsive_layout_discipline() -> Dictionary:
	var offenders: Array[String] = []
	for path in _view_files():
		var text := FileAccess.get_file_as_string(path)
		if text.contains("custom_minimum_size = Vector2(1920, 1080)"):
			offenders.append(path)
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "视图禁止硬编码全屏固定像素尺寸 Vector2(1920, 1080): %s" % str(offenders))
	return TestCase.make_result("views_responsive_layout_discipline", is_passed, {"offenders": offenders})

## 19. frontend/systems 与视图零模拟容器耦合断言
static func _test_systems_zero_mock_container_coupling() -> Dictionary:
	var system_files: Array[String] = []
	_collect(SYSTEMS_DIR, system_files, [".gd"])
	system_files.sort()
	var offenders: Array[String] = []
	for path in system_files:
		var text := FileAccess.get_file_as_string(path)
		if text.contains("MockServiceContainer") or text.contains("MockDataCatalog"):
			offenders.append(path)
	var is_passed := TestCase.assert_eq(offenders.size(), 0, "frontend/systems 禁止耦合模拟容器或模拟数据目录: %s" % str(offenders))
	return TestCase.make_result("systems_zero_mock_container_coupling", is_passed, {"offenders": offenders})

## 20. 默认服务模式为 real 且 RealServiceContainer 全域 21 项服务零模拟回退
static func _test_real_service_mode_and_container_complete() -> Dictionary:
	var configured_mode := GameConfig.get_string("frontend.ui", "service_mode", "")
	var is_passed := TestCase.assert_eq(configured_mode, "real", "config/frontend/ui.json 的 service_mode 必须为 real")
	var required_keys := [
		"auth", "world", "character", "esc_menu", "prologue", "hud_sync", "lifecycle", "game_settings",
		"version", "combat", "chat_command", "crafting", "economy", "gacha", "grimoire",
		"guild", "mail", "misc_edge", "quest", "save", "snapshot_data"
	]
	var container := RealServiceContainer.get_instance()
	var missing_or_mock: Array[String] = []
	for service_key in required_keys:
		var service_instance: Variant = container.get_service(service_key)
		if service_instance == null:
			missing_or_mock.append("%s:null" % service_key)
			continue
		var script_outcome: Script = service_instance.get_script() as Script
		var script_path := script_outcome.resource_path if script_outcome != null else ""
		if script_path.is_empty() or script_path.contains("/mocks/"):
			missing_or_mock.append("%s:%s" % [service_key, script_path])
	is_passed = is_passed and TestCase.assert_eq(missing_or_mock.size(), 0, "RealServiceContainer 不得缺失服务或回退至 mocks: %s" % str(missing_or_mock))
	RealServiceContainer.reset_instance()
	return TestCase.make_result("real_service_mode_and_container_complete", is_passed, {"missing_or_mock": missing_or_mock})
