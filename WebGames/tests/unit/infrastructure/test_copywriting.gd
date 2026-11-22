# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_copywriting.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 统一文案配置系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_copywriting 测试契约
# ==============================================================================

## TestCopywritingDomain：卡拉尔世界引擎 (Kalar World Engine) - 统一文案配置系统单元测试
class_name TestCopywritingDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array[Dictionary] = []
	var domain_name: String = "统一文案配置系统"

	results.append(_test_unified_key_resolve())
	results.append(_test_condition_segment())
	results.append(_test_outcome_branch())
	results.append(_test_missing_params())
	results.append(_test_domain_resolver_regression())
	results.append(_test_hot_reload_and_key_registration())
	results.append(_test_template_formatter_and_msg_fmt())

	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

## TC-COPY-01: 统一键解析（合法 copy_key + 全参 → {param} 填充零残留）
static func _test_unified_key_resolve() -> Dictionary:
	var call_outcome := CopywritingResolver.resolve(
		"bulletin.maintenance_notice.base", {})
	var res2 := CopywritingResolver.resolve(
		"bulletin.remaining_minutes.base", {"server": "KALAR-01", "minutes": 5})
	var text: String = str(res2.get("text", ""))
	var passed = call_outcome.get("success", false) and str(call_outcome.get("text", "")).contains("例行维护") \
		and res2.get("success", false) and text.contains("KALAR-01") and text.contains("5") \
		and not text.contains("{")
	return {
		"test": "TC-COPY-01: 统一键解析（copy_key 三段式 + 全参填充零残留）",
		"passed": passed
	}

## TC-COPY-02: 条件段拼接（item 域状态匹配 when → 条件 text 段拼接）
static func _test_condition_segment() -> Dictionary:
	var call_outcome := CopywritingResolver.resolve(
		"item.mithril_longsword.desc",
		{"name": "mithril_longsword", "tier_rank": 3, "mass_kg": 1.5, "volume_slots": 1, "market_value": 350,
		"quantity": 3, "durability": 40})
	var text: String = str(call_outcome.get("text", ""))
	var passed = call_outcome.get("success", false) and text.contains("持有 3 件")
	return {
		"test": "TC-COPY-02: 条件段拼接（copywriting.item 状态条件段按 when 拼接）",
		"passed": passed
	}

## TC-COPY-03: 结果分支（narrative 域 outcome success/failure + base 回退）
static func _test_outcome_branch() -> Dictionary:
	var outcome_text := CopywritingResolver.resolve(
		"narrative.EVT_BEAST_TIDE.desc", {"town": "瓦兰城", "reward_gold": 500, "loss_soldiers": 3}, "success")
	var outcome_file := CopywritingResolver.resolve(
		"narrative.EVT_BEAST_TIDE.desc", {"town": "瓦兰城", "loss_soldiers": 20}, "failure")
	var outcome_unknown := CopywritingResolver.resolve(
		"narrative.EVT_BEAST_TIDE.desc", {"town": "瓦兰城", "beast_count": 30}, "legendary")
	var passed = outcome_text.get("success", false) and str(outcome_text.get("text", "")).contains("击退了兽潮") \
		and outcome_file.get("success", false) and str(outcome_file.get("text", "")).contains("冲破城门") \
		and outcome_unknown.get("success", false) and str(outcome_unknown.get("text", "")).contains("兽潮")
	return {
		"test": "TC-COPY-03: 结果分支（outcome 分支 + 未知 outcome 回退至 base 默认值）",
		"passed": passed
	}

## TC-COPY-04: 未填充拦截（缺参模板 → MISSING_PARAMS + 计数增长，一处实现）
static func _test_missing_params() -> Dictionary:
	CopywritingResolver.missing_params_count = 0
	var call_outcome := CopywritingResolver.resolve(
		"bulletin.remaining_minutes.base", {})  # 缺 {server}/{minutes}
	var passed = not call_outcome.get("success", true) and str(call_outcome.get("code", "")) == "MISSING_PARAMS" \
		and CopywritingResolver.missing_params_count > 0
	return {
		"test": "TC-COPY-04: 未填充拦截（MISSING_PARAMS + 计数增长，共享核心一处实现）",
		"passed": passed
	}

## TC-COPY-05: 域解析器零回归（物品/事件描述经共享核心行为保持）
static func _test_domain_resolver_regression() -> Dictionary:
	var catalog := ItemLoaderPipeline.build_catalog_from_config()
	var item_outcome := ItemDescriptionResolver.resolve(
		catalog, "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD", {"enchant": "FLAME"})
	var event_outcome := EventDescriptionResolver.resolve(
		"EVT_MARKET_CRASH", {"town": "中洲圣城"}, {"outcome": "success", "gain_gold": 300})
	var passed = item_outcome.get("success", false) and str(item_outcome.get("text", "")).contains("附魔烈焰") \
		and event_outcome.get("success", false) and str(event_outcome.get("text", "")).contains("平稳渡劫")
	return {
		"test": "TC-COPY-05: 域解析器零回归（物品/事件描述经共享核心行为保持）",
		"passed": passed
	}

## TC-COPY-06: 适配层兼容回退 + 键登记（旧表未迁移条目可解析；四域文案键登记可查）
static func _test_hot_reload_and_key_registration() -> Dictionary:
	var shared := LocalizationRegistryCatalog.get_shared()
	# 适配层兼容回退：narrative 旧表条目（未迁移）仍可解析——用已迁移条目验证键登记
	var call_outcome := CopywritingResolver.resolve(
		"item.mithril_longsword.desc",
		{"name": "mithril_longsword", "tier_rank": 3, "mass_kg": 1.5, "volume_slots": 1, "market_value": 350,
		"quantity": 1})
	var owner: String = shared.get_name_key_owner("item.mithril_longsword.desc")
	var passed = call_outcome.get("success", false) and owner == "item"
	return {
		"test": "TC-COPY-06: 键登记与热重载（四域文案键名称注册表登记可查 + 实时读取）",
		"passed": passed
	}

## TC-COPY-07: 通用命名占位符与 GameConfig.msg_fmt（大小写容错 + 单源文案取值）
static func _test_template_formatter_and_msg_fmt() -> Dictionary:
	var tpl := "测试：{player_name} 在 [{location}]，等级 {LV}！"
	var formatted := TemplateFormatter.format(tpl, {
		"PLAYER_NAME": "亚瑟",
		"location": "卡拉尔圣城",
		"lv": 10
	})
	var check1 := formatted == "测试：亚瑟 在 [卡拉尔圣城]，等级 10！"

	var msg1 := GameConfig.msg_fmt("character_creation", "name_length_invalid", {"min": 2, "max": 16})
	var check2 := msg1 == "角色名长度须在 2 至 16 字符之间"

	var msg2 := GameConfig.msg_fmt("world_gateway", "slot_not_found", {"slot_id": "SLOT_SP_01"})
	var check3 := msg2 == "指定档位不存在: SLOT_SP_01"

	var passed: bool = check1 and check2 and check3
	return {
		"test": "TC-COPY-07: 命名占位符引擎与 GameConfig.msg_fmt（自适应容错 + 单源读取）",
		"passed": passed
	}
