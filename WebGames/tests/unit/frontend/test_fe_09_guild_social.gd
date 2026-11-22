# ==============================================================================
# 模块归属: 测试体系 (Tests · Frontend Unit & View Tests)
# 文件路径: res://tests/unit/frontend/test_fe_09_guild_social.gd
# 架构定位: Frontend System & View Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_fe_runner | 上游: frontend/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 前端第9卷: 社交与公会系统白模测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_fe_09_guild_social 测试契约
# ==============================================================================

## TestFE09GuildSocial：卡拉尔世界引擎 (Kalar World Engine) - 前端第9卷: 社交与公会系统白模测试
class_name TestFE09GuildSocial
extends RefCounted

const FeMountHelper = preload("res://tests/unit/frontend/fe_mount_test_helper.gd")

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "FE Vol 09: 社交与公会系统（公会管理/RBAC职位/科技）"

	results.append(_test_guild_snapshot_loading())
	results.append(_test_rbac_management_permissions())
	results.append(_test_guild_tech_tree_rendering())
	results.append(_test_mounted_real_guild_social())

	var passed_count: int = 0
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

static func _test_guild_snapshot_loading() -> Dictionary:
	var view = GuildSocialView.new()
	view.apply_snapshot({
		"guild_name": "圣光骑士团",
		"guild_level": 3,
		"guild_funds": 50000,
		"members": [
			{"account_id": "ACC_LEADER", "role": "LEADER", "contribution": 12000}
		],
		"techs": []
	})

	var passed: Variant = (view.guild_name == "圣光骑士团") and (view.vault_gold == 50000) and (view.member_roster.size() == 1)
	view.free()
	return {
		"test": "TC-FE09-01: 公会基本信息与金库余额快照装载",
		"passed": passed
	}

static func _test_rbac_management_permissions() -> Dictionary:
	var view = GuildSocialView.new()
	var passed_leader = view.can_manage_members("LEADER")
	var passed_officer = view.can_manage_members("OFFICER")
	var no_member = view.can_manage_members("MEMBER")

	var passed: Variant = passed_leader and passed_officer and (not no_member)
	view.free()
	return {
		"test": "TC-FE09-02: 职位RBAC权限矩阵管理按钮显示权限鉴别",
		"passed": passed
	}

static func _test_guild_tech_tree_rendering() -> Dictionary:
	var view = GuildSocialView.new()
	view.apply_snapshot({
		"guild_name": "商会联盟",
		"guild_level": 2,
		"guild_funds": 10000,
		"members": [],
		"techs": [
			{"tech_id": "TECH_EXP_BOOST", "level": 2, "max_level": 5},
			{"tech_id": "TECH_VAULT_EXPAND", "level": 1, "max_level": 3}
		]
	})

	var passed: Variant = (view.tech_nodes.size() == 2) and (view.tech_nodes[0].level == 2)
	view.free()
	return {
		"test": "TC-FE09-03: 驻地科技树等级与被动光环数据装载",
		"passed": passed
	}

static func _test_mounted_real_guild_social() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var mount_handle := FeMountHelper.mount_scene("res://frontend/views/guild_social/guild_social_view.tscn", "real")
	var passed := bool(mount_handle.get("ok", false))
	var mounted_view: GuildSocialView = mount_handle.get("view", null) as GuildSocialView
	if mounted_view != null:
		mounted_view.apply_snapshot({
			"guild_name": "DawnWing",
			"guild_level": 3,
			"guild_funds": 50000,
			"members": [
				{"account_id": "ACC_LEADER", "role": "LEADER", "contribution": 12000}
			],
			"techs": []
		})
		mounted_view._on_guild_manage_pressed()
		mounted_view._on_tab_changed(1)
		passed = passed and mounted_view.is_mounted_in_tree() and mounted_view.get_child_count() > 0 and mounted_view.can_manage_members("LEADER")
	FeMountHelper.unmount_scene(mount_handle)
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {
		"test": "TC-FE09-04: 真场景挂载 guild_social_view.tscn（real 模式公会管理与零残留）",
		"passed": passed and (orphan_after <= orphan_before)
	}
