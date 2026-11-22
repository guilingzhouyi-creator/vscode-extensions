# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_snapshot_engineering_harness_pipeline.gd
# 架构定位: End-to-End Integration Test Pipeline
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 覆盖快照 DTO 往返、环境守卫熔断、典型快照目录、链式 Builder 构造、 全域状态实体装配、HUD 状态就绪、现场冻结抓取与对称清理反装配全生命周期。 需求源:
# 路线图规划阶段快照测试工程模式与数据插桩流水线规范
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：快照测试工程模式与全域数据流插桩端到端流水线
# ==============================================================================

## TestSnapshotEngineeringHarnessPipeline：覆盖快照 DTO 往返、环境守卫熔断、典型快照目录、链式 Builder 构造、 全域状态实体装配、HUD
## 状态就绪、现
class_name TestSnapshotEngineeringHarnessPipeline
extends TestCase

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_snapshot_dto_round_trip_and_reset())
	results.append(test_environment_guard_blocking_and_permission())
	results.append(test_predefined_catalog_fixtures())
	results.append(test_fluent_snapshot_builder())
	results.append(test_snapshot_injection_hydration_and_hud_sync())
	results.append(test_runtime_state_capture_and_rehydration())
	results.append(test_teardown_isolation_and_no_residual())

	return TestCase.pack_results("快照测试工程模式与全域数据流插桩流水线", results)

# ---- TC-SEH-01: 快照 DTO 序列化往返自洽性与 reset_state 复位 ----
static func test_snapshot_dto_round_trip_and_reset() -> Dictionary:
	var is_passed := true
	var snapshot_bundle := TestSnapshotBundleDTO.new()
	snapshot_bundle.snapshot_id = "SNAP_VERIFY_01"
	snapshot_bundle.account_id = "ACC_TEST_01"
	snapshot_bundle.username = "HeroTester"
	snapshot_bundle.character_name = "HeroTester"
	snapshot_bundle.race_id = "ELF"
	snapshot_bundle.level = 10
	snapshot_bundle.wallet_data = {"gold": 9999, "mana_monocrystals": 42}
	snapshot_bundle.physiology_data = {"current_hp": 88, "max_hp": 100}
	snapshot_bundle.inventory_items = [{"item_uid": "ITEM_TEST_01", "count": 2}]

	var mapping_data := snapshot_bundle.to_dict()
	var restored := TestSnapshotBundleDTO.from_dict(mapping_data)

	is_passed = assert_eq(restored.snapshot_id, "SNAP_VERIFY_01", "TC-SEH-01A: 快照 ID 应一致") and is_passed
	is_passed = assert_eq(restored.race_id, "ELF", "TC-SEH-01B: 种族应无损恢复") and is_passed
	is_passed = assert_eq(int(restored.wallet_data.get("gold", 0)), 9999, "TC-SEH-01C: 金币应一致") and is_passed
	is_passed = assert_eq(int(restored.wallet_data.get("mana_monocrystals", 0)), 42, "TC-SEH-01D: 魔单晶应一致") and is_passed
	is_passed = assert_eq(restored.inventory_items.size(), 1, "TC-SEH-01E: 物品列表长度应一致") and is_passed

	snapshot_bundle.reset_state()
	is_passed = assert_eq(snapshot_bundle.snapshot_id, "", "TC-SEH-01F: reset_state 后 ID 应清空") and is_passed
	is_passed = assert_eq(snapshot_bundle.character_name, "", "TC-SEH-01G: 角色名应清空") and is_passed
	is_passed = assert_eq(snapshot_bundle.inventory_items.size(), 0, "TC-SEH-01H: 物品列表应清空") and is_passed

	return make_result("TC-SEH-01: 快照 DTO 序列化往返自洽性与 reset_state 复位", is_passed)

# ---- TC-SEH-02: 环境守卫 Debug 放行与非 Debug 熔断阻断 ----
static func test_environment_guard_blocking_and_permission() -> Dictionary:
	var is_passed := true
	# 1. 默认环境放行验证
	is_passed = assert_true(SnapshotEnvironmentGuard.is_injection_permitted(), "TC-SEH-02A: 测试运行期应允许注入") and is_passed

	# 2. 模拟生产非 Debug 环境下的熔断拦截
	SnapshotEnvironmentGuard.set_test_override(true, false)
	var check_blocked := SnapshotEnvironmentGuard.validate_injection_environment()
	is_passed = assert_false(bool(check_blocked.get("permitted", true)), "TC-SEH-02B: 非调试环境应被绝对拦截") and is_passed
	is_passed = assert_eq(String(check_blocked.get("error_code", "")), SnapshotEnvironmentGuard.ERROR_TEST_MODE_DISABLED, "TC-SEH-02C: 应返回 ERR_TEST_MODE_DISABLED") and is_passed

	# 3. 拦截状态下调用注入求解器直接阻断
	var snapshot_bundle := SnapshotCatalog.fixture_novice_spawned()
	var inject_outcome := SnapshotInjectionSolver.inject_and_hydrate(snapshot_bundle)
	is_passed = assert_false(bool(inject_outcome.get("success", true)), "TC-SEH-02D: 生产非调试环境注入求解器应直接拒绝") and is_passed

	# 4. 恢复环境
	SnapshotEnvironmentGuard.reset_for_test()
	is_passed = assert_true(SnapshotEnvironmentGuard.is_injection_permitted(), "TC-SEH-02E: 复位后应恢复正常") and is_passed

	return make_result("TC-SEH-02: 环境守卫 Debug 放行与非 Debug 熔断阻断", is_passed)

# ---- TC-SEH-03: 预置快照库四模版完整性与数据契约断言 ----
static func test_predefined_catalog_fixtures() -> Dictionary:
	var is_passed := true
	var novice := SnapshotCatalog.fixture_novice_spawned()
	is_passed = assert_eq(novice.snapshot_id, "FIXTURE_NOVICE_SPAWNED", "TC-SEH-03A: 初生态快照 ID 正确") and is_passed
	is_passed = assert_eq(novice.level, 1, "TC-SEH-03B: 初生态等级应为 1") and is_passed
	is_passed = assert_gt(novice.inventory_items.size(), 0, "TC-SEH-03C: 初生态应携带新手装备") and is_passed

	var mid := SnapshotCatalog.fixture_mid_explorer()
	is_passed = assert_eq(mid.snapshot_id, "FIXTURE_MID_EXPLORER", "TC-SEH-03D: 进阶态快照 ID 正确") and is_passed
	is_passed = assert_eq(mid.race_id, "ELF", "TC-SEH-03E: 进阶态种族应为 ELF") and is_passed
	is_passed = assert_eq(mid.level, 25, "TC-SEH-03F: 进阶态等级应为 25") and is_passed

	var late := SnapshotCatalog.fixture_late_hero()
	is_passed = assert_eq(late.snapshot_id, "FIXTURE_LATE_HERO", "TC-SEH-03G: 终局态快照 ID 正确") and is_passed
	is_passed = assert_eq(late.level, 60, "TC-SEH-03H: 终局态等级应为 60") and is_passed
	is_passed = assert_gt(int(late.wallet_data.get("gold", 0)), 50000, "TC-SEH-03I: 终局态金币应充沛") and is_passed

	var critical := SnapshotCatalog.fixture_combat_critical()
	is_passed = assert_eq(critical.snapshot_id, "FIXTURE_COMBAT_CRITICAL", "TC-SEH-03J: 极限战斗态快照 ID 正确") and is_passed
	is_passed = assert_lte(float(critical.physiology_data.get("current_hp", 100)), 10.0, "TC-SEH-03K: 极限态血量应极低") and is_passed

	return make_result("TC-SEH-03: 预置快照库四模版完整性与数据契约断言", is_passed)

# ---- TC-SEH-04: 链式 Builder 动态构造与目标字段自洽 ----
static func test_fluent_snapshot_builder() -> Dictionary:
	var is_passed := true
	var snapshot_bundle: TestSnapshotBundleDTO = TestSnapshotBuilder.create("SNAP_CUSTOM_FORGE") \
		.with_account("ACC_BUILDER_01", "CustomCrafter") \
		.with_character("MasterSmith", "DWARF", "MALE", 35) \
		.with_hp(500, 500) \
		.with_mp(200, 200) \
		.with_wallet(15000, 30) \
		.with_item({"item_uid": "HAMMER_ANVIL_01", "template_id": "forging_hammer", "tier": "EPIC"}) \
		.at_location("DWARVEN_IRON_FORGE", 128.5, 256.0) \
		.at_stage("STAGE_06_HUD_SYNC") \
		.with_domain_extension("workshop", {"forge_level": 5}) \
		.build()

	is_passed = assert_eq(snapshot_bundle.snapshot_id, "SNAP_CUSTOM_FORGE", "TC-SEH-04A: Builder 产出 ID 应一致") and is_passed
	is_passed = assert_eq(snapshot_bundle.character_name, "MasterSmith", "TC-SEH-04B: 角色名应一致") and is_passed
	is_passed = assert_eq(snapshot_bundle.race_id, "DWARF", "TC-SEH-04C: 种族应为 DWARF") and is_passed
	is_passed = assert_eq(snapshot_bundle.level, 35, "TC-SEH-04D: 等级应为 35") and is_passed
	is_passed = assert_eq(int(snapshot_bundle.wallet_data.get("gold", 0)), 15000, "TC-SEH-04E: 金币数量应精准映射") and is_passed
	is_passed = assert_eq(int(snapshot_bundle.wallet_data.get("mana_monocrystals", 0)), 30, "TC-SEH-04F: 魔单晶应精准映射") and is_passed
	is_passed = assert_eq(snapshot_bundle.location_name, "DWARVEN_IRON_FORGE", "TC-SEH-04G: 空间位置应一致") and is_passed
	is_passed = assert_true(snapshot_bundle.domain_extensions.has("workshop"), "TC-SEH-04H: 领域扩展应保留") and is_passed

	return make_result("TC-SEH-04: 链式 Builder 动态构造与目标字段自洽", is_passed)

# ---- TC-SEH-05: 全域快照注入装配与 HUD 首帧同步直达 ----
static func test_snapshot_injection_hydration_and_hud_sync() -> Dictionary:
	var is_passed := true
	var snapshot_bundle := SnapshotCatalog.fixture_mid_explorer()
	var call_outcome := SnapshotInjectionSolver.inject_and_hydrate(snapshot_bundle, "STAGE_06_HUD_SYNC")

	is_passed = assert_true(bool(call_outcome.get("success", false)), "TC-SEH-05A: 快照注入应成功") and is_passed
	is_passed = assert_eq(String(call_outcome.get("error_code", "")), "OK", "TC-SEH-05B: 错误码应为 OK") and is_passed

	var session_context = call_outcome.get("session_context", null)
	is_passed = assert_not_null(session_context, "TC-SEH-05C: 会话上下文不应为空") and is_passed
	if session_context != null:
		is_passed = assert_eq(session_context.character_name, "SylphExplorer", "TC-SEH-05D: 会话角色名应一致") and is_passed
		is_passed = assert_eq(session_context.race_id, "ELF", "TC-SEH-05E: 种族应为 ELF") and is_passed
		is_passed = assert_eq(session_context.current_stage_index, 6, "TC-SEH-05F: 阶段序号应直接定位至 6") and is_passed

	var hud_snapshot = call_outcome.get("hud_snapshot", null)
	is_passed = assert_not_null(hud_snapshot, "TC-SEH-05G: HUD快照不应为空") and is_passed
	if hud_snapshot != null:
		is_passed = assert_eq(hud_snapshot.character_name, "SylphExplorer", "TC-SEH-05H: HUD角色名应一致") and is_passed
		is_passed = assert_eq(hud_snapshot.wallet_gold, 5000, "TC-SEH-05I: HUD金币数应真实装载自快照") and is_passed

	var fsm = GameLifecycleManager.get_instance()
	is_passed = assert_eq(fsm.get_current_phase(), GameLifecycleModel.LifecyclePhase.RUNNING, "TC-SEH-05J: 状态机应已激活进入 RUNNING") and is_passed

	var repository_instance := AccountRepository.get_instance()
	is_passed = assert_true(repository_instance.has_account(snapshot_bundle.account_id), "TC-SEH-05K: AccountRepository 应已登记快照账号") and is_passed
	var hydrated_account: AccountProfile = repository_instance.find_by_id(snapshot_bundle.account_id)
	is_passed = assert_not_null(hydrated_account, "TC-SEH-05L: 快照装载账号聚合不应为空") and is_passed
	if hydrated_account != null:
		is_passed = assert_eq(hydrated_account.username, snapshot_bundle.username, "TC-SEH-05M: 账号用户名应与快照一致") and is_passed
		is_passed = assert_eq(hydrated_account.active_slot_id, snapshot_bundle.slot_id, "TC-SEH-05N: 活跃槽位应正确注入") and is_passed
	var account_by_name: AccountProfile = repository_instance.find_by_username(snapshot_bundle.username)
	is_passed = assert_not_null(account_by_name, "TC-SEH-05O: 用户名大小写不敏感索引应命中") and is_passed

	SnapshotInjectionSolver.teardown_snapshot(session_context)
	return make_result("TC-SEH-05: 全域快照注入装配与 HUD 首帧同步直达", is_passed)

# ---- TC-SEH-06: 运行时现场状态抓取与二次注入复原流程 ----
static func test_runtime_state_capture_and_rehydration() -> Dictionary:
	var is_passed := true
	# 1. 注入初始快照
	var init_snapshot := SnapshotCatalog.fixture_novice_spawned()
	var inject_outcome := SnapshotInjectionSolver.inject_and_hydrate(init_snapshot)
	var session_context = inject_outcome.get("session_context", null)

	# 2. 模拟运行时状态变化（通过钱包对象直接改变货币）
	var wallet: CharacterWalletEntity = inject_outcome.get("wallet_entity", null)
	if wallet != null:
		wallet.gold = 7777

	# 3. 现场一键冻结捕获
	var captured_snapshot := SnapshotCaptureTool.capture_current_state("CHECKPOINT_DYNAMIC_01", "运行时现场捕获快照")
	is_passed = assert_eq(captured_snapshot.snapshot_id, "CHECKPOINT_DYNAMIC_01", "TC-SEH-06A: 捕获快照 ID 正确") and is_passed

	# 4. 导出为 JSON 字符串验证
	var json_string := SnapshotCaptureTool.capture_to_json_string("CHECKPOINT_DYNAMIC_01")
	is_passed = assert_true(json_string.contains("CHECKPOINT_DYNAMIC_01"), "TC-SEH-06B: JSON 串应包含快照 ID") and is_passed

	# 5. 清理后二次反向注入还原
	SnapshotInjectionSolver.teardown_snapshot(session_context)
	var second_inject := SnapshotInjectionSolver.inject_and_hydrate(captured_snapshot)
	is_passed = assert_true(bool(second_inject.get("success", false)), "TC-SEH-06C: 现场捕获快照应能无损二次注入") and is_passed

	var second_context = second_inject.get("session_context", null)
	SnapshotInjectionSolver.teardown_snapshot(second_context)
	return make_result("TC-SEH-06: 运行时现场状态抓取与二次注入复原流程", is_passed)

# ---- TC-SEH-07: 测试执行后对称清理与状态机反装配零残留 ----
static func test_teardown_isolation_and_no_residual() -> Dictionary:
	var is_passed := true
	var snapshot_bundle := SnapshotCatalog.fixture_combat_critical()
	var call_outcome := SnapshotInjectionSolver.inject_and_hydrate(snapshot_bundle)
	var session_context = call_outcome.get("session_context", null)

	var repository_before := AccountRepository.get_instance()
	is_passed = assert_true(repository_before.has_account(snapshot_bundle.account_id), "TC-SEH-07A: 清理前账号应在仓储中就绪") and is_passed

	# 执行清理
	SnapshotInjectionSolver.teardown_snapshot(session_context)

	var fsm = GameLifecycleManager.get_instance()
	is_passed = assert_eq(fsm.get_current_phase(), GameLifecycleModel.LifecyclePhase.UNINITIALIZED, "TC-SEH-07B: 状态机应完全复位为 UNINITIALIZED") and is_passed

	var repository_after := AccountRepository.get_instance()
	is_passed = assert_false(repository_after.has_account(snapshot_bundle.account_id), "TC-SEH-07C: teardown 后仓储中账号应已被完全清理") and is_passed
	is_passed = assert_eq(repository_after.get_account_count(), 0, "TC-SEH-07D: 仓储重置后账号数应为 0 零残留") and is_passed

	return make_result("TC-SEH-07: 测试执行后对称清理与状态机反装配零残留", is_passed)
