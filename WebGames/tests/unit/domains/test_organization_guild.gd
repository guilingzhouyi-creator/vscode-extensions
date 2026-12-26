# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_organization_guild.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 27 组织公会系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_organization_guild 测试契约
# ==============================================================================

## TestOrganizationGuildDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 27 组织公会系统单元测试
class_name TestOrganizationGuildDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 27: 原生与自创组织公会自治管理系统"

	results.append(_test_rbac_governance_and_treasury())
	results.append(_test_diplomatic_relations_matrix())
	results.append(_test_tech_upgrade_and_buff_calculation())
	# 新增：金库取款符号守卫
	results.append(_test_negative_withdraw_rejected())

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

static func _test_rbac_governance_and_treasury() -> Dictionary:
	var guild := OrganizationAggregate.new("ORG_CRUSADE_01", "晨曦圣十字军团", OrganizationAggregate.OrganizationType.PLAYER_CREATED_CUSTOM)
	guild.add_member("ACC_MASTER", "团长亚瑟", OrganizationAggregate.GuildRole.GUILD_MASTER)
	guild.add_member("ACC_NOVICE", "见习见习生", OrganizationAggregate.GuildRole.NOVICE)
	guild.treasury_gold_coins = 2000
	guild.treasury_mana_crystals = 50

	# 见习生尝试提取金库 -> 拦截 (PERMISSION_DENIED)
	var res1 = OrganizationGovernanceSolver.withdraw_from_treasury(guild, "ACC_NOVICE", 100, 0)
	# 会长提取金库 -> 成功
	var res2 = OrganizationGovernanceSolver.withdraw_from_treasury(guild, "ACC_MASTER", 500, 10)

	var passed: Variant = (not res1.success) and (res1.error_code == "PERMISSION_DENIED") and res2.success and (guild.treasury_gold_coins == 1500) and (guild.treasury_mana_crystals == 40)
	return {
		"test": "TC-ORG-01: 组织职位 RBAC 鉴权与公共金库出纳审计",
		"passed": passed
	}

static func _test_diplomatic_relations_matrix() -> Dictionary:
	var guild := OrganizationAggregate.new("ORG_A", "秘术兄弟会")
	guild.add_member("ACC_MASTER", "大法师", OrganizationAggregate.GuildRole.GUILD_MASTER)
	guild.add_member("ACC_OFFICER", "执事", OrganizationAggregate.GuildRole.OFFICER)

	# 长老尝试宣战 -> 拦截
	var res1 = OrganizationGovernanceSolver.set_diplomatic_stance(guild, "ACC_OFFICER", "ORG_B", OrganizationAggregate.DiplomaticStance.AT_WAR)
	# 会长宣战 -> 成功
	var res2 = OrganizationGovernanceSolver.set_diplomatic_stance(guild, "ACC_MASTER", "ORG_B", OrganizationAggregate.DiplomaticStance.AT_WAR)

	var passed: Variant = (not res1.success) and res2.success and (guild.diplomatic_relations["ORG_B"] == OrganizationAggregate.DiplomaticStance.AT_WAR)
	return {
		"test": "TC-ORG-02: 公会最高外交宣战权限与矩阵迁移",
		"passed": passed
	}

static func _test_tech_upgrade_and_buff_calculation() -> Dictionary:
	var guild := OrganizationAggregate.new("ORG_C", "铁血工匠盟")
	guild.add_member("ACC_MASTER", "大工匠", OrganizationAggregate.GuildRole.GUILD_MASTER)
	guild.treasury_gold_coins = 5000
	guild.treasury_mana_crystals = 100

	var outcome_up = OrganizationTechFSM.upgrade_facility(guild, "ACC_MASTER", "BLACKSMITH_FORGE")
	var buffs = OrganizationTechFSM.calculate_guild_buff_modifiers(guild)

	var passed: Variant = outcome_up.success and (outcome_up.new_level == 2) and (guild.treasury_gold_coins == 4500) and (is_equal_approx(buffs["equipment_durability_loss_reduction"], 0.08))
	return {
		"test": "TC-ORG-03: 驻地科技设施升级与全员光环增益结算",
		"passed": passed
	}

## L3：金库取款符号守卫——负金额不得经「-=」凭空入账（修复前恒通过余额比较）
static func _test_negative_withdraw_rejected() -> Dictionary:
	var guild := OrganizationAggregate.new("ORG_SIGN", "符号守卫团", OrganizationAggregate.OrganizationType.PLAYER_CREATED_CUSTOM)
	guild.add_member("ACC_MASTER", "团长", OrganizationAggregate.GuildRole.GUILD_MASTER)
	guild.treasury_gold_coins = 1000
	guild.treasury_mana_crystals = 50

	var outcome_neg = OrganizationGovernanceSolver.withdraw_from_treasury(guild, "ACC_MASTER", -100, 0)
	var outcome_neg_crystal = OrganizationGovernanceSolver.withdraw_from_treasury(guild, "ACC_MASTER", 0, -5)
	var passed: Variant = (not outcome_neg.success) and outcome_neg.error_code == "INVALID_AMOUNT" \
		and (not outcome_neg_crystal.success) and outcome_neg_crystal.error_code == "INVALID_AMOUNT" \
		and guild.treasury_gold_coins == 1000 and guild.treasury_mana_crystals == 50
	return {
		"test": "TC-ORG-04: 金库取款符号守卫（L3：负金额 INVALID_AMOUNT、金库分毫不动）",
		"passed": passed
	}
