# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_save_secondary_load_and_dual_stream_pipeline.gd
# 架构定位: End-to-End Integration Test Pipeline
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 覆盖「复合鉴权自动注册/登录 ➔ 多世界默认槽位防御 ➔ 边界A/B双模式判定与分流 ➔ 世界主页HUD汇聚同步 ➔ ESC呼出菜单 ➔ 优雅停机安全反装配」全生命周期无头断言。
# 需求源: 路线图规划阶段存档二次载入与复合鉴权双模式分流规范
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：存档二次载入与复合鉴权双模式分流端到端流水线
# ==============================================================================

## TestSaveSecondaryLoadAndDualStreamPipeline：覆盖「复合鉴权自动注册/登录 ➔ 多世界默认槽位防御 ➔ 边界A/B双模式判定与分流 ➔
## 世界主页HUD汇聚同步 ➔ E
class_name TestSaveSecondaryLoadAndDualStreamPipeline
extends TestCase

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array[Dictionary] = []
	results.append(test_composite_auth_auto_registration_and_login())
	results.append(test_multi_world_slot_placeholder_defense())
	results.append(test_boundary_a_prologue_replay_stream())
	results.append(test_boundary_b_mature_save_direct_restore())
	results.append(test_converged_hud_state_synchronization())
	results.append(test_esc_menu_and_graceful_shutdown_teardown())
	results.append(test_dto_serialization_and_reset_state())

	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	return TestCase.pack_results("存档二次载入与复合鉴权双模式分流端到端流水线", results)

static func _make_test_account_store() -> Dictionary:
	# Non-empty sentinel keeps AuthService strictly in-memory so test accounts never touch
	# user://accounts.
	var sentinel := AccountProfile.new()
	sentinel.account_id = "__TEST_ISOLATED_SENTINEL__"
	return {"__sentinel": sentinel}

# ---- TC-SLD-01: 复合鉴权自动注册与登录双模流转 ----
static func test_composite_auth_auto_registration_and_login() -> Dictionary:
	var store := _make_test_account_store()
	var username := "AdventurerAlpha"
	var password := "SecurePass_2026"
	var is_passed := true

	# 1. 自动注册模式 (MODE_AUTO)
	var auto_request := AccountCompositeAuthDTO.Request.new(username, password, AccountCompositeAuthDTO.MODE_AUTO, "FP_DEV_01")
	var auto_response := AuthService.composite_authenticate(auto_request, store)

	is_passed = assert_true(auto_response.success, "TC-SLD-01A: 首次复合鉴权应自动完成注册并成功返回") and is_passed
	is_passed = assert_true(auto_response.is_new_registration, "TC-SLD-01B: 应标识为新注册用户") and is_passed
	is_passed = assert_false(auto_response.session_token.is_empty(), "TC-SLD-01C: 应签发有效 SessionToken") and is_passed
	is_passed = assert_eq(auto_response.username, username, "TC-SLD-01D: 用户名应一致") and is_passed
	is_passed = assert_true(store.has(auto_response.account_id), "TC-SLD-01E: 账号应持久化至账号存储") and is_passed

	# 2. 已有账号再次鉴权（同一接口自动转为登录）
	var login_request := AccountCompositeAuthDTO.Request.new(username, password, AccountCompositeAuthDTO.MODE_AUTO, "FP_DEV_01")
	var login_response := AuthService.composite_authenticate(login_request, store)

	is_passed = assert_true(login_response.success, "TC-SLD-01F: 已有用户再次鉴权应成功登录") and is_passed
	is_passed = assert_false(login_response.is_new_registration, "TC-SLD-01G: 已有用户不应标记为新注册") and is_passed
	is_passed = assert_eq(login_response.account_id, auto_response.account_id, "TC-SLD-01H: 账号ID应保持一致") and is_passed

	# 3. 错误密码拦截
	var wrong_request := AccountCompositeAuthDTO.Request.new(username, "WrongPassword", AccountCompositeAuthDTO.MODE_AUTO, "FP_DEV_01")
	var wrong_response := AuthService.composite_authenticate(wrong_request, store)
	is_passed = assert_false(wrong_response.success, "TC-SLD-01I: 错误口令应被拦截") and is_passed

	# 4. 纯登录模式对未注册用户阻断
	var login_only_request := AccountCompositeAuthDTO.Request.new("NonExistentUser", "AnyPass", AccountCompositeAuthDTO.MODE_LOGIN_ONLY)
	var login_only_response := AuthService.composite_authenticate(login_only_request, store)
	is_passed = assert_false(login_only_response.success, "TC-SLD-01J: 纯登录模式未注册账号应报错") and is_passed
	is_passed = assert_eq(login_only_response.error_code, "ERR_ACCOUNT_NOT_FOUND", "TC-SLD-01K: 应返回 ERR_ACCOUNT_NOT_FOUND") and is_passed

	return make_result("TC-SLD-01: 复合鉴权自动注册与登录双模流转", is_passed)

# ---- TC-SLD-02: 多世界槽位占位符防御校验 ----
static func test_multi_world_slot_placeholder_defense() -> Dictionary:
	var account := AccountProfile.new()
	account.account_id = "ACC_TEST_WORLD_01"
	var is_passed := true

	# 默认单人世界槽位
	is_passed = assert_eq(account.get_active_world_slot(), AccountProfile.WORLD_DEFAULT_SP_01, "TC-SLD-02A: 默认活跃世界应为 WORLD_DEFAULT_SP_01") and is_passed

	# 未绑定世界槽位判定
	is_passed = assert_true(account.is_world_slot_placeholder("WORLD_RESERVED_SP_02"), "TC-SLD-02B: 预留槽位应判定为占位符") and is_passed
	is_passed = assert_true(account.is_world_slot_placeholder("WORLD_NON_EXISTENT"), "TC-SLD-02C: 未登记世界应判定为占位符") and is_passed

	# 占位符校验严格阻断（Fail-Closed，无默然降级）
	var strict_value := SaveLoadRoutingSolver.validate_world_slot(account, "WORLD_RESERVED_SP_02")
	is_passed = assert_false(strict_value.success, "TC-SLD-02D: 访问占位符世界应阻断") and is_passed
	is_passed = assert_eq(strict_value.error_code, "UNBOUND_WORLD_SLOT", "TC-SLD-02E: 错误码应为 UNBOUND_WORLD_SLOT") and is_passed

	var bound_value := SaveLoadRoutingSolver.validate_world_slot(account, AccountProfile.WORLD_DEFAULT_SP_01)
	is_passed = assert_true(bound_value.success, "TC-SLD-02F: 已绑定默认世界槽位应校验通过") and is_passed
	is_passed = assert_eq(bound_value.world_id, AccountProfile.WORLD_DEFAULT_SP_01, "TC-SLD-02G: 返回世界 ID 应与输入一致") and is_passed

	return make_result("TC-SLD-02: 多世界槽位占位符防御校验", is_passed)

static func _run_default_secondary_load(account: AccountProfile, slot: SaveSlotDTO) -> Dictionary:
	var session_context := {
		"account": account,
		"slot": slot,
		"target_world_id": AccountProfile.WORLD_DEFAULT_SP_01
	}
	return SaveLoadRoutingSolver.execute_secondary_load(session_context)

# ---- TC-SLD-03: 边界 A 判定与序章重放重初始化流 ----
static func test_boundary_a_prologue_replay_stream() -> Dictionary:
	var account := AccountProfile.new()
	account.account_id = "ACC_BOUNDARY_A"
	var is_passed := true

	# 首次建档后直接退出（未完成序章，play_time == 0）
	var slot := SaveSlotDTO.new()
	slot.slot_id = "SLOT_01"
	slot.character_name = "NoviceRunner"
	slot.prologue_completed = false
	slot.play_time_seconds = 0
	account.add_slot_summary(slot)

	# 判定分流求解
	var path := SaveLoadRoutingSolver.evaluate_entry_path(slot)
	is_passed = assert_eq(path, SaveLoadRoutingSolver.ENTRY_PATH_PROLOGUE_REPLAY, "TC-SLD-03A: 边界A应判定为序章重放流") and is_passed

	# 执行二次载入流转
	var call_outcome := _run_default_secondary_load(account, slot)

	is_passed = assert_true(call_outcome.success, "TC-SLD-03B: 边界A流转应执行成功") and is_passed
	is_passed = assert_eq(call_outcome.entry_path, SaveLoadRoutingSolver.ENTRY_PATH_PROLOGUE_REPLAY, "TC-SLD-03C: 应返回序章重放路径") and is_passed
	is_passed = assert_true(call_outcome.replayed, "TC-SLD-03D: 应标记已重放序章") and is_passed
	is_passed = assert_not_null(call_outcome.prologue_context, "TC-SLD-03E: 应生成序章执行上下文") and is_passed
	is_passed = assert_not_null(call_outcome.event_packet, "TC-SLD-03F: 应派发首步事件包") and is_passed
	is_passed = assert_false(slot.prologue_completed, "TC-SLD-03G: 档位序章完成态应保持未完成以便重新体验") and is_passed

	return make_result("TC-SLD-03: 边界 A 判定与序章重放重初始化流", is_passed)

# ---- TC-SLD-04: 边界 B 判定与成熟物理存档反装配直载流 ----
static func test_boundary_b_mature_save_direct_restore() -> Dictionary:
	var account := AccountProfile.new()
	account.account_id = "ACC_BOUNDARY_B_" + str(Time.get_ticks_usec())
	var is_passed := true

	# 已玩一段时间的成熟存档（序章已完成，play_time > 0）
	var slot := SaveSlotDTO.new()
	slot.slot_id = "SLOT_TEST_MATURE_01"
	slot.character_name = "VeteranHero"
	slot.prologue_completed = true
	slot.play_time_seconds = 7200
	account.add_slot_summary(slot)

	# 判定分流求解
	var path := SaveLoadRoutingSolver.evaluate_entry_path(slot)
	is_passed = assert_eq(path, SaveLoadRoutingSolver.ENTRY_PATH_DIRECT_RESTORE, "TC-SLD-04A: 边界B应判定为成熟存档直载流") and is_passed

	# 同名槽位的其他账号已有物理档案。当前账号缺档时应明确失败。
	var save_payload := {
		"version": 1,
		"data": {
			"character_info": {"name": "VeteranHero", "level": 25},
			"wallet": {"gold": 8888, "crystals": 12}
		}
	}
	var mode := WorldGatewayModel.GameMode.SINGLE_PLAYER
	var other_key := SaveDataAccessLayer.scoped_slot_name(account.account_id + "_OTHER", mode, slot.world_id, slot.slot_id)
	var other_write := SaveDataAccessLayer.save_game(other_key, save_payload)
	is_passed = assert_true(other_write.success, "TC-SLD-04F: 其他账号同名槽位写入成功") and is_passed
	var missing := _run_default_secondary_load(account, slot)
	is_passed = assert_false(missing.success, "TC-SLD-04G: 当前账号缺档应明确失败") and is_passed
	is_passed = assert_eq(missing.get("error_code"), "FILE_NOT_EXIST", "TC-SLD-04H: 缺档返回读取错误") and is_passed

	var owned_key := SaveDataAccessLayer.scoped_slot_name(account.account_id, mode, slot.world_id, slot.slot_id)
	var owned_write := SaveDataAccessLayer.save_game(owned_key, save_payload)
	is_passed = assert_true(owned_write.success, "TC-SLD-04I: 当前账号物理档写入成功") and is_passed

	# 执行二次载入流转
	var call_outcome := _run_default_secondary_load(account, slot)

	is_passed = assert_true(call_outcome.success, "TC-SLD-04B: 边界B直载流转应成功") and is_passed
	is_passed = assert_eq(call_outcome.entry_path, SaveLoadRoutingSolver.ENTRY_PATH_DIRECT_RESTORE, "TC-SLD-04C: 应返回直载路径") and is_passed
	is_passed = assert_false(call_outcome.replayed, "TC-SLD-04D: 绝对严禁重放序章") and is_passed
	is_passed = assert_true(call_outcome.physical_save_loaded, "TC-SLD-04E: 应成功读取并反装配物理存档") and is_passed

	return make_result("TC-SLD-04: 边界 B 判定与成熟物理存档反装配直载流", is_passed)

# ---- TC-SLD-05: 汇聚进入主页 HUD 状态快照同步 ----
static func test_converged_hud_state_synchronization() -> Dictionary:
	var account := AccountProfile.new()
	account.account_id = "ACC_HUD_SYNC"
	var is_passed := true

	var slot := SaveSlotDTO.new()
	slot.slot_id = "SLOT_HUD_01"
	slot.character_name = "SyncChampion"
	slot.current_location_name = "中洲·圣城大殿"

	var physiology = CharacterPhysiologySheet.new()
	physiology.race_id = "ELF"

	var wallet = CharacterWalletEntity.new()
	wallet.gold = 3500
	wallet.mana_monocrystals = 50

	var snapshot: AuthoritativeHudSnapshotDTO = SaveLoadRoutingSolver.synchronize_hud_entry(account, slot, physiology, wallet)

	is_passed = assert_not_null(snapshot, "TC-SLD-05A: HUD快照不应为空") and is_passed
	if snapshot != null:
		is_passed = assert_eq(snapshot.character_name, "SyncChampion", "TC-SLD-05B: 快照角色名应一致") and is_passed
		is_passed = assert_eq(snapshot.race_id, "ELF", "TC-SLD-05C: 快照种族应真实还原自生理表") and is_passed
		is_passed = assert_eq(snapshot.wallet_gold, 3500, "TC-SLD-05D: 金币数量应精准映射") and is_passed
		is_passed = assert_eq(snapshot.wallet_mana_monocrystals, 50, "TC-SLD-05E: 魔单晶应精准映射") and is_passed
		is_passed = assert_eq(snapshot.current_location_id, "中洲·圣城大殿", "TC-SLD-05F: 空间位置应真实同步") and is_passed

	return make_result("TC-SLD-05: 汇聚进入主页 HUD 状态快照同步", is_passed)

# ---- TC-SLD-06: ESC 呼出菜单与优雅停机反装配 ----
static func test_esc_menu_and_graceful_shutdown_teardown() -> Dictionary:
	var is_passed := true
	# 1. 验证 ESC 菜单选项配置
	var options := SaveLoadRoutingSolver.get_esc_menu_options()
	is_passed = assert_eq(options.size(), 4, "TC-SLD-06A: ESC 菜单应包含4项核心动作") and is_passed
	var actions: Array[String] = []
	for option in options:
		actions.append(String(option.get("action", "")))
	is_passed = assert_true(actions.has("RESUME"), "TC-SLD-06B: 菜单应包含继续冒险") and is_passed
	is_passed = assert_true(actions.has("SETTINGS"), "TC-SLD-06C: 菜单应包含系统设置") and is_passed
	is_passed = assert_true(actions.has("SAVE"), "TC-SLD-06D: 菜单应包含保存进度") and is_passed
	is_passed = assert_true(actions.has("EXIT"), "TC-SLD-06E: 菜单应包含退出游戏") and is_passed

	# 2. 准备生命周期状态机并执行退出
	GameLifecycleManager.reset_for_test()
	GameBootstrap.assemble()
	var fsm = GameLifecycleManager.get_instance()
	fsm.transition_to(GameLifecycleModel.LifecyclePhase.BOOT_INITIALIZING)
	fsm.transition_to(GameLifecycleModel.LifecyclePhase.RUNNING)

	var shutdown_response := SaveLoadRoutingSolver.execute_esc_exit("SLOT_ESC_01")
	is_passed = assert_true(shutdown_response.success, "TC-SLD-06F: ESC退出应顺利完成安全停机") and is_passed
	is_passed = assert_eq(shutdown_response.error_code, "OK", "TC-SLD-06G: 停机错误码应为 OK") and is_passed
	is_passed = assert_eq(fsm.get_current_phase(), GameLifecycleModel.LifecyclePhase.STOPPED, "TC-SLD-06H: 状态机应进入 STOPPED 终态") and is_passed

	GameLifecycleManager.reset_for_test()
	return make_result("TC-SLD-06: ESC 呼出菜单与优雅停机反装配", is_passed)

# ---- TC-SLD-07: DTO 序列化双向无损与对象池复位 ----
static func test_dto_serialization_and_reset_state() -> Dictionary:
	var is_passed := true
	# 1. AccountCompositeAuthDTO Request 往返与复位
	var request_envelope := AccountCompositeAuthDTO.Request.new("HeroOne", "Plain123", AccountCompositeAuthDTO.MODE_LOGIN_ONLY, "FP_99")
	var request_mapping := request_envelope.to_dto()
	is_passed = assert_eq(request_mapping.get("username", ""), "HeroOne", "TC-SLD-07A: Request 序列化字段应正确") and is_passed
	request_envelope.reset_state()
	is_passed = assert_eq(request_envelope.username, "", "TC-SLD-07B: reset_state 后用户名应清空") and is_passed

	# 2. AccountCompositeAuthDTO Response 往返与复位
	var response_envelope := AccountCompositeAuthDTO.Response.new()
	response_envelope.success = true
	response_envelope.username = "HeroOne"
	response_envelope.session_token = "TOK_ABC_123"
	var response_mapping := response_envelope.to_dto()
	var restored_response := AccountCompositeAuthDTO.Response.from_dto(response_mapping)
	is_passed = assert_true(restored_response.success, "TC-SLD-07C: Response 反序列化成功状态应保持") and is_passed
	is_passed = assert_eq(restored_response.session_token, "TOK_ABC_123", "TC-SLD-07D: Token 应保持一致") and is_passed
	response_envelope.reset_state()
	is_passed = assert_false(response_envelope.success, "TC-SLD-07E: reset_state 后 success 应重置为 false") and is_passed

	# 3. SaveSlotDTO 往返与复位
	var slot := SaveSlotDTO.new()
	slot.slot_id = "SLOT_DTO_01"
	slot.character_name = "SlotTraveler"
	slot.prologue_completed = true
	slot.world_slot_status = "OCCUPIED"
	slot.world_id = "WORLD_DEFAULT_SP_01"

	var slot_mapping := slot.serialize()
	var restored_slot := SaveSlotDTO.deserialize(slot_mapping)
	is_passed = assert_true(restored_slot.prologue_completed, "TC-SLD-07F: prologue_completed 序列化往返应无损") and is_passed
	is_passed = assert_eq(restored_slot.world_slot_status, "OCCUPIED", "TC-SLD-07G: world_slot_status 应无损") and is_passed
	is_passed = assert_eq(restored_slot.world_id, "WORLD_DEFAULT_SP_01", "TC-SLD-07H: world_id 应无损") and is_passed

	slot.reset_state()
	is_passed = assert_false(slot.prologue_completed, "TC-SLD-07I: reset_state 后 prologue_completed 应恢复默认 false") and is_passed

	return make_result("TC-SLD-07: DTO 序列化双向无损与对象池复位", is_passed)
