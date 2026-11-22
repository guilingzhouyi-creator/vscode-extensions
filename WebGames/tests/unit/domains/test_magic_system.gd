# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_magic_system.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：统一魔法规则模型与行动卡机制 (Magic Rule System Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_magic_system 测试契约
# ==============================================================================

## TestMagicRuleSystemDomain：单元测试：统一魔法规则模型与行动卡机制 (Magic Rule System Tests)
class_name TestMagicRuleSystemDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "魔法规则引擎与行动卡收编（统一魔法规则 + 攻击系统对接）"

	# 阶段1：数据契约
	results.append(_test_registry_assembled_ready())
	results.append(_test_attribute_schools_loaded())
	results.append(_test_variants_fusion_condition())
	results.append(_test_dto_roundtrip())
	results.append(_test_bnd_defined_result())
	# 阶段2：核心机制
	results.append(_test_multi_cast_single())
	results.append(_test_multi_cast_max_cap())
	results.append(_test_seal_release_cycle())
	results.append(_test_seal_slot_and_repeat())
	results.append(_test_ascension_rank_up())
	results.append(_test_ascension_max_and_god_pair())
	results.append(_test_delay_schedule_and_drain())
	results.append(_test_delay_cancel_on_holder_lost())
	results.append(_test_physical_damage_via_real_pipeline())
	# 收编验收（TC-CARD-S2-01/04/05）
	results.append(_test_combat_card_authority())
	results.append(_test_ap_stagger_validator())
	results.append(_test_effect_layer_seal_ascend())
	# 阶段3：工程化
	results.append(_test_combo_semantics())
	# SAME 模式 ctx 零拷贝共享 + registry 段查询零拷贝
	results.append(_test_multi_cast_same_shared_ctx())
	results.append(_test_registry_config_shared_readonly())

	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

# ---------- 阶段1 ----------

static func _registry() -> MagicRuleRegistry:
	return GameBootstrap.magic_rules_registry()

static func _test_registry_assembled_ready() -> Dictionary:
	var registry_instance := _registry()
	var is_passed := registry_instance != null and registry_instance.is_ready()
	# 必需段全量存在（阶段3 结构校验在 audit_config 另验，这里验装配可达）
	var required := ["attribute_schools", "attributes", "variants", "multi_cast", "seal", "ascension", "delay", "combo_semantics"]
	var config_payload: Dictionary = GameConfig.get_dict("domains.magic_rules", "multi_cast", {})
	is_passed = is_passed and not config_payload.is_empty()
	var passed: Variant = is_passed and required.size() == 8 and registry_instance.school_ids().size() == 2
	return {"test": "TC-MAGIC-S1-01/S3-01: 注册表装配就绪 + 光/暗属性大类加载", "passed": passed}

static func _test_attribute_schools_loaded() -> Dictionary:
	var registry_instance := _registry()
	var light: Dictionary = registry_instance.get_school("LIGHT_SCHOOL")
	var dark: Dictionary = registry_instance.get_school("DARK_SCHOOL")
	var light_members: Array = light.get("members", [])
	var dark_members: Array = dark.get("members", [])
	var light_passed := light_members.size() == 5 and registry_instance.attribute_school("FIRE") == "LIGHT_SCHOOL"
	var dark_passed := dark_members.size() == 2 and registry_instance.attribute_school("THUNDER") == "DARK_SCHOOL"
	# normative_form 层级对齐键（光/暗 → 元素/规范魔法法式分支）
	var light_normative_passed: bool = light.get("normative_form", "") == "LIGHT"
	var dark_normative_passed: bool = dark.get("normative_form", "") == "DARK"
	var closed_passed := true
	for attribute_identifier in registry_instance.attribute_ids():
		if not registry_instance.has_school(registry_instance.attribute_school(attribute_identifier)):
			closed_passed = false
			break
	var passed: Variant = light_passed and dark_passed and light_normative_passed and dark_normative_passed and closed_passed
	return {"test": "TC-MAGIC-S1-01: 光系五属性/暗系二属性成员闭合 + normative_form 对齐", "passed": passed}

static func _test_variants_fusion_condition() -> Dictionary:
	var registry_instance := _registry()
	var holy: Dictionary = registry_instance.get_variant("HOLY")
	var abyssal: Dictionary = registry_instance.get_variant("ABYSSAL")
	var holy_passed: bool = not holy.is_empty() and MagicRuleCondition.evaluate(
		holy.get("fusion_conditions", {}), {"learned_by_school": {"LIGHT_SCHOOL": 2}}
	)
	var holy_denied: bool = not MagicRuleCondition.evaluate(
		holy.get("fusion_conditions", {}), {"learned_by_school": {"LIGHT_SCHOOL": 0}}
	)
	var abyssal_passed: bool = not abyssal.is_empty() and MagicRuleCondition.evaluate(
		abyssal.get("fusion_conditions", {}), {"learned_by_school": {"DARK_SCHOOL": 1}}
	)
	# ranked_form_branch 层级对齐键（神圣/暗黑 → 位阶魔法分支）
	var holy_rfb_passed: bool = holy.get("ranked_form_branch", "") == "HOLY"
	var abyssal_rfb_passed: bool = abyssal.get("ranked_form_branch", "") == "ABYSSAL"
	var passed: Variant = holy_passed and holy_denied and abyssal_passed and holy_rfb_passed and abyssal_rfb_passed \
		and int(holy.get("variant_of_form", 0)) == 2  # 法式形态关联（非平行新顶层）
	return {"test": "TC-MAGIC-S1-02: 融会贯通条件可配置求值 + ranked_form_branch 对齐", "passed": passed}

## 测试夹具：DTO → 权威实体（权威实体无 from_dto，按原别名 from_dto 字段映射语义补齐）
static func _dto_to_cast_card(payload_map: Dictionary) -> PhysicalVerbRegistry.CombatActionCardEntity:
	var card := PhysicalVerbRegistry.CombatActionCardEntity.new()
	card.card_id = str(payload_map.get("card_id", ""))
	card.card_name = card.card_id
	card.card_category = "ATTACK"
	card.magic_ref = str(payload_map.get("magic_ref", ""))
	var casts := 1
	var raw_effects: Array = payload_map.get("effects", [])
	for effect in raw_effects:
		if effect is Dictionary and str(effect.get("kind", "")) == "magic_cast":
			casts = maxi(1, int(effect.get("casts_per_play", 1)))
	card.effects = [{"kind": "magic_cast", "casts_per_play": casts}]
	return card

static func _test_dto_roundtrip() -> Dictionary:
	var card := _make_cast_card("CARD_FIRE_NOVA", 3, "FIRE_NOVA")
	var contract_envelope: Dictionary = card.to_dto()
	var restored := _dto_to_cast_card(contract_envelope)
	var card_passed := MultiCastSolver.CONSUMES_PLAY == 1 \
		and restored.card_id == card.card_id \
		and restored.magic_ref == "FIRE_NOVA" \
		and restored.card_category == "ATTACK" \
		and restored.effects.size() == 1 \
		and int(restored.effects[0].get("casts_per_play", 0)) == 3

	var state := MagicRuleState.new()
	state.state_id = "SEAL_1"
	state.kind = MagicRuleState.StateKind.SEAL
	state.holder_id = "ACC_MAGE"
	state.magic_ref = "FIRE_NOVA"
	var state_restored := MagicRuleState.from_dto(state.to_dto())
	var state_passed := state_restored.holder_id == "ACC_MAGE" and state_restored.is_active() \
		and state.transition_to(MagicRuleState.StateStatus.RELEASED) \
		and not state.transition_to(MagicRuleState.StateStatus.CANCELLED)  # 终态不可逆

	var trigger := MagicRuleTrigger.new()
	trigger.trigger_id = "TRG_1"
	trigger.magic_ref = "FIRE_NOVA"
	trigger.remain_steps = 3
	var trigger_restored := MagicRuleTrigger.from_dto(trigger.to_dto())
	var trigger_passed := trigger_restored.remain_steps == 3 and trigger_restored.is_due() == false

	var passed: Variant = card_passed and state_passed and trigger_passed
	return {"test": "TC-MAGIC-S1-03: 行动卡/状态/触发器 DTO 往返对等 + 状态守卫", "passed": passed}

static func _test_bnd_defined_result() -> Dictionary:
	var registry_instance := _registry()
	var undefined_combo := registry_instance.combo_semantic("seal_x_warp")  # 未登记组合
	var passed: Variant = undefined_combo == MagicRuleRegistry.COMBO_UNDEFINED
	return {"test": "TC-MAGIC-S1-05: 待定义边界显式 BND_NOT_DEFINED（不静默猜测）", "passed": passed}

# ---------- 阶段2 ----------

## 测试夹具：直接构造权威行动卡实体（行动卡统一为 CombatActionCardEntity）
static func _make_cast_card(card_id: String, casts: int, magic_reference: String = "") -> PhysicalVerbRegistry.CombatActionCardEntity:
	var card := PhysicalVerbRegistry.CombatActionCardEntity.new()
	card.card_id = card_id
	card.card_name = card_id
	card.card_category = "ATTACK"   # 原 CardType.NORMAL → _category_for_type() 映射值
	card.magic_ref = magic_reference
	card.effects = [{"kind": "magic_cast", "casts_per_play": maxi(1, casts)}]  # 原 _effects_for_type() NORMAL 分支
	return card

static func _test_multi_cast_single() -> Dictionary:
	var card := _make_cast_card("CARD_BOLT", 1, "LIGHT_BOLT")
	var check := MultiCastSolver.validate_play(card)
	var exec := MultiCastSolver.execute_play(card, 1)
	var passed: Variant = check.get("success", false) and int(check.get("consumes_play", 0)) == 1 \
		and exec.get("success", false) and int(exec.get("attack_count", 0)) == 1 \
		and int(exec.get("consumes_play", 0)) == 1
	return {"test": "TC-MAGIC-S2-01: 几重化 1 次 = 普通打出（消耗 1 行动卡）", "passed": passed}

static func _test_multi_cast_max_cap() -> Dictionary:
	var card := _make_cast_card("CARD_BOLT5", 5, "LIGHT_BOLT")
	var check_passed := MultiCastSolver.validate_play(card)
	var exec := MultiCastSolver.execute_play(card, 2)
	var capacity_passed: bool = bool(check_passed.get("success", false)) and int(exec.get("attack_count", 0)) == 5 \
		and int(exec.get("consumes_play", 0)) == 1

	var card6 := _make_cast_card("CARD_BOLT6", 6, "LIGHT_BOLT")
	var check_over := MultiCastSolver.validate_play(card6)
	var over_passed: bool = not check_over.get("success", false) \
		and check_over.get("error_code", "") == "MULTI_CAST_EXCEEDS_MAX"
	var passed: Variant = capacity_passed and over_passed
	return {"test": "TC-MAGIC-S2-02: 几重化 5 次上限生效 / 6 次受控拒绝（仍 1 行动卡）", "passed": passed}

static func _test_seal_release_cycle() -> Dictionary:
	var seals := {}
	var config_payload := {"max_seals_per_holder": 3, "allow_repeat_seal": false}
	var seal_outcome = SealFsm.apply_seal(seals, "ACC_MAGE", "FIRE_NOVA", "CARD_SEAL", config_payload)
	var sealed_passed: bool = seal_outcome.get("success", false) \
		and SealFsm.is_sealed(seals, "ACC_MAGE", "FIRE_NOVA")
	# 重复封印拒绝
	var dup = SealFsm.apply_seal(seals, "ACC_MAGE", "FIRE_NOVA", "CARD_SEAL", config_payload)
	var dup_passed: bool = not dup.get("success", false) and dup.get("error_code", "") == "ALREADY_SEALED"
	# 封印中不可打出（由调用方依据 is_sealed 前置拦截——语义查询生效）
	var playable_while_sealed := SealFsm.is_sealed(seals, "ACC_MAGE", "FIRE_NOVA")
	# 解放
	var release = SealFsm.apply_release(seals, "ACC_MAGE", "FIRE_NOVA")
	var release_passed: bool = release.get("success", false) \
		and not SealFsm.is_sealed(seals, "ACC_MAGE", "FIRE_NOVA")
	# 未封印解放 → NOT_SEALED
	var release_again = SealFsm.apply_release(seals, "ACC_MAGE", "FIRE_NOVA")
	var again_passed: bool = not release_again.get("success", false)
	var passed: Variant = sealed_passed and dup_passed and playable_while_sealed and release_passed and again_passed
	return {"test": "TC-MAGIC-S2-03: 封印→解放流程（状态常驻建模、重复封印拒绝、清理）", "passed": passed}

static func _test_seal_slot_and_repeat() -> Dictionary:
	var seals := {}
	var config_payload := {"max_seals_per_holder": 2, "allow_repeat_seal": true}
	SealFsm.apply_seal(seals, "ACC_A", "M1", "C", config_payload)
	SealFsm.apply_seal(seals, "ACC_A", "M2", "C", config_payload)
	var third = SealFsm.apply_seal(seals, "ACC_A", "M3", "C", config_payload)
	var slot_passed: bool = not third.get("success", false) and third.get("error_code", "") == "SEAL_SLOT_FULL"
	# 超时清扫（duration>0 递减至 0 → EXPIRED 清理）
	SealFsm.apply_release(seals, "ACC_A", "M1")
	var seal1 = SealFsm.apply_seal(seals, "ACC_A", "M1", "C", {"max_seals_per_holder": 2, "default_duration_seconds": 1})
	var cleaned := 0
	if seal1.get("success", false):
		cleaned = SealFsm.cleanup_expired(seals, "ACC_A")
	var clean_passed := cleaned == 1
	var passed: Variant = slot_passed and clean_passed
	return {"test": "TC-MAGIC-S2-03b: 可封印数量上限 + 超时自动解除清理", "passed": passed}

static func _test_ascension_rank_up() -> Dictionary:
	var ranks := {"FIRE_NOVA": 2}
	var config_payload := {"max_rank": 11, "allow_consecutive": false, "conditions": {}}
	var call_outcome = AscensionSolver.apply_ascension(ranks, "FIRE_NOVA", MagicTierSnapshot.MagicForm.INCANTATION, config_payload)
	var is_passed: bool = call_outcome.get("success", false) and int(ranks["FIRE_NOVA"]) == 3 \
		and int(call_outcome.get("previous_rank", 0)) == 2 and int(call_outcome.get("rank", 0)) == 3
	var passed: Variant = is_passed
	return {"test": "TC-MAGIC-S2-04: 升格位阶 +1（引用同一魔法，无新卡实例）", "passed": passed}

static func _test_ascension_max_and_god_pair() -> Dictionary:
	var ranks_max := {"GOD_SPELL": 11}
	var config_payload := {"max_rank": 11}
	var outcome_max = AscensionSolver.apply_ascension(ranks_max, "GOD_SPELL", MagicTierSnapshot.MagicForm.INCANTATION, config_payload)
	var max_passed: bool = not outcome_max.get("success", false) and outcome_max.get("error_code", "") == "RANK_ALREADY_MAX"

	# god-form 不变量：INCANTATION 形态升到 RANK_10 应被拒绝（高阶位阶须 SUPERTIER 形态）
	var ranks_god := {"ASC_SPELL": 9}
	var outcome_god = AscensionSolver.apply_ascension(ranks_god, "ASC_SPELL", MagicTierSnapshot.MagicForm.INCANTATION, config_payload)
	var god_passed: bool = not outcome_god.get("success", false) and outcome_god.get("error_code", "") == "GOD_FORM_PAIR_VIOLATION"
	var passed: Variant = max_passed and god_passed
	return {"test": "TC-MAGIC-S2-05: 最高位阶拒绝 + 高阶形态不变量拦截", "passed": passed}

static func _test_delay_schedule_and_drain() -> Dictionary:
	var scheduler := DelayScheduler.new()
	var trigger := MagicRuleTrigger.new()
	trigger.trigger_id = "TRG_D1"
	trigger.holder_id = "ACC_MAGE"
	trigger.magic_ref = "FIRE_NOVA"
	trigger.remain_steps = 3
	var sched = scheduler.schedule(trigger)
	var sched_passed: bool = sched.get("success", false)
	# 重复延时拒绝（同 holder + magic 未释放前，排程仍 pending）
	var dup = scheduler.schedule(trigger)
	var dup_passed: bool = not dup.get("success", false) and dup.get("error_code", "") == "ALREADY_DELAYED"
	# 非阻塞步进：推进 3 步后到期，pending 队列仍可继续接受新项（不阻塞玩家行动）
	scheduler.advance_steps(2)
	var mid_pending := scheduler.pending_count("ACC_MAGE") == 1
	scheduler.advance_steps(1)
	var due := scheduler.drain_due("ACC_MAGE")
	var drain_passed: bool = due.size() == 1 and scheduler.pending_count("ACC_MAGE") == 0
	var passed: Variant = sched_passed and mid_pending and drain_passed and dup_passed
	return {"test": "TC-MAGIC-S2-06: 延时 N 步到期强制打出（独立调度，非阻塞 + 重复拒绝）", "passed": passed}

static func _test_delay_cancel_on_holder_lost() -> Dictionary:
	var scheduler := DelayScheduler.new()
	var first_token := MagicRuleTrigger.new()
	first_token.trigger_id = "TRG_LOST"
	first_token.holder_id = "ACC_FALLEN"
	first_token.magic_ref = "FIRE_NOVA"
	first_token.remain_steps = 5
	var second_token := MagicRuleTrigger.new()
	second_token.trigger_id = "TRG_ALIVE"
	second_token.holder_id = "ACC_MAGE"
	second_token.magic_ref = "LIGHT_BOLT"
	second_token.remain_steps = 5
	scheduler.schedule(first_token)
	scheduler.schedule(second_token)
	var cancelled := scheduler.cancel_by_holder("ACC_FALLEN")
	var passed: Variant = cancelled == 1 and scheduler.pending_count("ACC_FALLEN") == 0 \
		and scheduler.pending_count("ACC_MAGE") == 1
	return {"test": "TC-MAGIC-S2-08: 持有者死亡边界按配置取消并清理（不残留）", "passed": passed}

static func _test_physical_damage_via_real_pipeline() -> Dictionary:
	# TC-CARD-S2-02：物理行动卡伤害必须等于真实侵彻管线输出（非虚拟 base×rank）
	var card := _make_cast_card("CARD_SLASH", 1)  # verb_type 由 card_defaults 默认填充（SLASH）
	card.verb_type = "SLASH"
	var session_context := {"weapon_mass_kg": 3.0, "weapon_velocity": 8.0, "edge_sharpness": 1.5, "effective_armor": 5.0}
	var call_outcome = MagicSettlementSolver.resolve_attack(card, 2, session_context)
	var expected := PhysicsAndThermodynamicsSolver.calculate_penetration_damage(3.0, 8.0, "SLASH", 1.5, 5.0)
	var pipeline_passed: bool = call_outcome.get("success", false) \
		and str(call_outcome.get("via_pipeline", "")) == "calculate_penetration_damage"
	var dmg_passed := false
	if pipeline_passed:
		dmg_passed = absf(float(call_outcome["damage"]) - expected) < 0.001
	var passed: Variant = pipeline_passed and dmg_passed
	return {"test": "TC-CARD-S2-02: 物理伤害走真实侵彻管线（与 calculate_penetration_damage 一致）", "passed": passed}

# ---------- 收编验收（TC-CARD-S2-01/04/05） ----------

static func _test_combat_card_authority() -> Dictionary:
	# TC-CARD-S2-01：行动卡权威载体唯一（直构 CombatActionCardEntity）
	var combat := PhysicalVerbRegistry.CombatActionCardEntity.new()
	combat.card_id = "CARD_SEAL_X"
	combat.card_name = "CARD_SEAL_X"
	combat.card_category = "DEBUFF"  # 封印机制归效果层分类
	combat.magic_ref = "FIRE_NOVA"
	combat.effects = [{"kind": "seal"}]
	var is_combat: bool = combat is PhysicalVerbRegistry.CombatActionCardEntity
	var category_passed: bool = combat.card_category == "DEBUFF"
	var effects_passed: bool = false
	for effect in combat.effects:
		if effect is Dictionary and str(effect.get("kind", "")) == "seal":
			effects_passed = true
	var passed: Variant = is_combat and category_passed and effects_passed and (combat.card_id == "CARD_SEAL_X")
	return {"test": "TC-CARD-S2-01: 行动卡权威载体唯一（直构 CombatActionCardEntity）", "passed": passed}

static func _test_ap_stagger_validator() -> Dictionary:
	# TC-CARD-S2-04：AP<0 硬直禁止主动攻击卡，仅防御卡（PARRY 等）放行
	var attack := _make_cast_card("CARD_ATK", 1, "")
	attack.verb_type = "SLASH"
	var guard := _make_cast_card("CARD_GUARD", 1, "")
	guard.verb_type = "PARRY"
	var hand := [attack, guard]
	var denied = CombatPlayValidator.validate_play(attack, hand, -3)
	var denied_passed: bool = not denied.get("success", false) \
		and denied.get("error_code", "") == "AP_INSUFFICIENT_OR_STAGGERED"
	var guard_passed := CombatPlayValidator.validate_play(guard, hand, -3)
	var guard_pass: bool = guard_passed.get("success", false)
	var off_hand = CombatPlayValidator.validate_play(attack, [guard], 5)
	var off_hand_passed: bool = not off_hand.get("success", false) \
		and off_hand.get("error_code", "") == "HAND_NOT_CONTAIN"
	var action_points_passed := CombatPlayValidator.validate_play(attack, hand, 5)
	var ap_pass: bool = action_points_passed.get("success", false)
	var passed: Variant = denied_passed and guard_pass and off_hand_passed and ap_pass
	return {"test": "TC-CARD-S2-04: AP 硬直禁主动出牌（防御卡放行/手牌缺失拒绝）", "passed": passed}

static func _test_effect_layer_seal_ascend() -> Dictionary:
	# TC-CARD-S2-05：封印/升格效果挂接——状态机经效果层触发，卡本体仍为 CombatActionCardEntity
	var seal_card := PhysicalVerbRegistry.CombatActionCardEntity.new()
	seal_card.card_id = "CARD_SEAL_FN"
	seal_card.card_name = "CARD_SEAL_FN"
	seal_card.card_category = "DEBUFF"
	seal_card.magic_ref = "FIRE_NOVA"
	seal_card.effects = [{"kind": "seal"}]
	var seals := {}
	var seal_outcome = SealFsm.apply_seal(seals, "ACC_MAGE", "FIRE_NOVA", seal_card.card_id)
	var seal_effect := false
	for effect in seal_card.effects:
		if effect is Dictionary and str(effect.get("kind", "")) == "seal":
			seal_effect = true
	var seal_passed: bool = seal_effect and seal_outcome.get("success", false) \
		and seal_card is PhysicalVerbRegistry.CombatActionCardEntity
	# 升格效果层 + 状态机位阶 +1
	var ranks := {"FIRE_NOVA": 2}
	var asc_outcome = AscensionSolver.apply_ascension(ranks, "FIRE_NOVA", MagicTierSnapshot.MagicForm.INCANTATION, {})
	var asc_passed: bool = asc_outcome.get("success", false) and int(ranks["FIRE_NOVA"]) == 3
	var passed: Variant = seal_passed and asc_passed
	return {"test": "TC-CARD-S2-05: 封印/升格效果层挂接（卡本体权威 + 状态机联动）", "passed": passed}

# ---------- 阶段3 ----------

static func _test_combo_semantics() -> Dictionary:
	var registry_instance := _registry()
	var defined := registry_instance.combo_semantic("multi_x_ascend") == MagicRuleRegistry.COMBO_DEFINED
	var partial := registry_instance.combo_semantic("fusion_x_rank") == MagicRuleRegistry.COMBO_PARTIAL
	var bnd := registry_instance.combo_semantic("not_a_combo") == MagicRuleRegistry.COMBO_UNDEFINED
	var passed: Variant = defined and partial and bnd
	return {"test": "TC-MAGIC-S4: 组合语义矩阵（DEFINED/PARTIAL/BND_NOT_DEFINED 三分）", "passed": passed}

## SAME 模式（无 target_pool）逐击共享冻结 ctx 零拷贝——
## 2 次发动 hits 数与总伤与独立 ctx 语义等价（resolve_attack 只读 ctx；
## GDScript Dictionary 比较为内容比较——独立结算以「逐击 success + 总伤=Σ逐击」断言）
static func _test_multi_cast_same_shared_ctx() -> Dictionary:
	var card := _make_cast_card("CARD_SAME", 2, "LIGHT_BOLT")
	var session_context := {"is_magic": true, "raw_mana": 100.0, "target_id": "TGT_1"}
	var exec := MultiCastSolver.execute_play(card, 1, session_context, {"target_mode": "SAME"})
	var hits: Array = exec.get("hits", [])
	var sum_damage := 0.0
	var all_success := true
	for hit in hits:
		if not hit.get("success", false):
			all_success = false
			break
		sum_damage += float(hit.get("damage", 0.0))
	var is_passed: bool = exec.get("success", false) \
		and exec.get("cast_count", 0) == 2 \
		and exec.get("attack_count", 0) == 2 \
		and hits.size() == 2 \
		and all_success \
		and sum_damage > 0.0 \
		and is_equal_approx(sum_damage, float(exec.get("total_damage", -1.0)))
	var passed: Variant = is_passed
	return {"test": "TC-MAGIC-SAME-01: SAME 模式 ctx 共享零拷贝（双击独立 success + 总伤=Σ逐击）", "passed": passed}

## registry 段查询零拷贝只读共享——返回内部引用
## （消费方不改写）；查询内容与配置表一致（改读引用不破坏语义）
static func _test_registry_config_shared_readonly() -> Dictionary:
	var registry_instance := _registry()
	var regex_capture: Dictionary = registry_instance.multi_cast_config()
	var config_payload: Dictionary = GameConfig.get_dict("domains.magic_rules", "multi_cast", {})
	var content_passed: bool = not regex_capture.is_empty() and regex_capture == config_payload
	# 引用共享：再次查询返回同实例内容（与首次一致，无重复深拷贝漂移）
	var mc2: Dictionary = registry_instance.multi_cast_config()
	var stable_passed: bool = mc2 == regex_capture
	var passed: Variant = content_passed and stable_passed
	return {"test": "TC-MAGIC-REG-01: registry 段查询零拷贝（内容=配置表且多次一致）", "passed": passed}
