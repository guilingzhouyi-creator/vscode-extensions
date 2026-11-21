# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/character_creation/save_slot_character_binder.gd
# 架构定位: Domain Logic Component
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore
#   配置: config/domains/character_creation.json | 信号: EventBus 领域广播
# 职责说明: 完成「后端派生属性 → 构造角色档案 → 绑定目标档位 → 生成开局事件包」的原子落档。
#   档位状态以 Dictionary 数据契约传入/回写，键集与 SaveSlotStateDTO.to_dto() 对齐
#   （slot_id/account_id/bound_world_id/bound_character_id/is_occupied/is_first_creation/
#   last_played_timestamp_utc），隔离对 world_gateway 域的跨文件类引用。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔无头领域隔离契约
# ==============================================================================

## SaveSlotCharacterBinder：Domain Logic Component
class_name SaveSlotCharacterBinder
extends RefCounted

# ==============================================================================
# 一、核心算法（原子落档）
# ==============================================================================

## 原子提交：校验档位占用 → 唯一角色 ID → 后端派生属性 → 构造 CharacterProfile
## → 档位绑定回写 → 生成 OpeningEventStreamDTO。
## 契约：request/slot_state 为空返回 INVALID_INPUT；slot_id 缺失返回 INVALID_SLOT_ID；
##       slot 已占用返回 SLOT_ALREADY_OCCUPIED（禁止覆盖创建）；
##       slot_state 原地更新并随结果返回（dict 引用语义）。
static func commit_creation_and_bind_slot(
	request: CharacterCreationRequestDTO,
	slot_state: Dictionary,
	race_definition: RaceDefinitionDTO
) -> Dictionary:
	var binding_result := {}
	if request == null or slot_state.is_empty():
		return {"success": false, "error_code": "INVALID_INPUT", "message": GameConfig.resolve_i18n_text("protocol.character_creation.invalid_binder_input")}

	var slot_id := str(slot_state.get("slot_id", ""))
	var account_id := str(slot_state.get("account_id", ""))
	if slot_id.is_empty():
		return {"success": false, "error_code": "INVALID_SLOT_ID", "message": GameConfig.resolve_i18n_text("protocol.character_creation.missing_slot_id")}

	if bool(slot_state.get("is_occupied", false)) and not str(slot_state.get("bound_character_id", "")).is_empty():
		return {"success": false, "error_code": "SLOT_ALREADY_OCCUPIED", "message": GameConfig.resolve_i18n_text("protocol.character_creation.slot_occupied")}

	# 1. 派生唯一角色 ID（档位维度稳定；账号下 slot 唯一 → 角色 ID 唯一）
	var new_character_id := "CHAR_" + account_id + "_" + slot_id

	# 2. 后端权威生成属性等级（L1 层；L2 系数/L3 实值由既有生理表模型承接）
	var baseline_stats := CharacterBaselineAttributeSolver.generate_baseline_attributes(race_definition)
	var attribute_levels: Dictionary = baseline_stats.get("attribute_levels", {})

	# 3. 构造角色档案与生理表/钱包实体（打通创角至主页 HUD 同步）
	var profile := CharacterProfile.new()
	profile.character_id = new_character_id
	profile.character_name = request.character_name
	profile.attributes = {
		"race_id": request.selected_race_id,
		"gender": request.selected_gender,
		"attribute_levels": attribute_levels.duplicate(true)
	}
	var sheet := _build_physiology_sheet(request.selected_race_id, attribute_levels)
	var wallet := CharacterWalletEntity.new()
	wallet.gold = GameConfig.get_int("domains.character_creation", "defaults/initial_gold_fallback", 50)

	# 4. 绑定档位（原地回写；首次创建标记消费后置 false）
	var is_first_creation := bool(slot_state.get("is_first_creation", true))
	slot_state["bound_character_id"] = new_character_id
	slot_state["is_occupied"] = true
	slot_state["is_first_creation"] = false
	slot_state["last_played_timestamp_utc"] = int(Time.get_unix_time_from_system())

	# 5. 生成开局事件包
	var opening := OpeningEventStreamDTO.new()
	opening.event_id = "EVT_OPENING_" + new_character_id
	opening.account_id = account_id
	opening.slot_id = slot_id
	opening.world_id = str(slot_state.get("bound_world_id", request.world_id))
	opening.character_id = new_character_id
	opening.character_name = request.character_name
	opening.race_id = request.selected_race_id
	opening.is_first_time_creation = is_first_creation
	opening.starting_location_id = GameConfig.get_string("domains.character_creation", "defaults/starting_location", "CENTRAL_CITY_PLAZA")
	opening.opening_quest_line_id = GameConfig.get_string("domains.character_creation", "defaults/initial_quest_line", "QUEST_PROLOGUE_01")
	opening.timestamp_utc = int(Time.get_unix_time_from_system())
	opening.narrative_context = {
		"welcome_message": GameConfig.msg_fmt("character_creation", "welcome_message", {"character_name": request.character_name})
	}

	binding_result["success"] = true
	binding_result["character_profile"] = profile
	binding_result["physiology_sheet"] = sheet
	binding_result["wallet"] = wallet
	binding_result["opening_event"] = opening
	binding_result["attribute_levels"] = attribute_levels
	binding_result["slot_state"] = slot_state
	return binding_result


## 依据种族与 L1 属性等级装配生理表并计算躯体机能
static func _build_physiology_sheet(race_id: String, attribute_levels: Dictionary) -> CharacterPhysiologySheet:
	var sheet := CharacterPhysiologySheet.new()
	sheet.race_id = race_id
	for stat_key in AttributeConversionEngine.DEFAULT_STAT_LIST:
		var stat_level := int(attribute_levels.get(stat_key, AttributeConversionEngine.min_level()))
		if not sheet.set_level(stat_key, stat_level):
			sheet.set_level(stat_key, AttributeConversionEngine.min_level())
		sheet.base_coefficients[stat_key] = AttributeConversionEngine.race_coefficient(race_id, stat_key)
	var lifespan_scales: Dictionary = GameConfig.get_dict("domains.character_creation", "defaults/lifespan_scales", {})
	sheet.lifespan_scale = float(lifespan_scales.get(race_id, lifespan_scales.get("DEFAULT", 1.0)))
	LifecycleAndPhysiologySolver.calculate_somatic_function(sheet)
	return sheet
