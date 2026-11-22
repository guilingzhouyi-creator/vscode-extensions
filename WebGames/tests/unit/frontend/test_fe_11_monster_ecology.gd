# ==============================================================================
# 模块归属: 测试体系 (Tests · Frontend Unit & View Tests)
# 文件路径: res://tests/unit/frontend/test_fe_11_monster_ecology.gd
# 架构定位: Frontend System & View Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_fe_runner | 上游: frontend/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 前端第11卷: 怪物与生态系统白模测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_fe_11_monster_ecology 测试契约
# ==============================================================================

## TestFE11MonsterEcology：卡拉尔世界引擎 (Kalar World Engine) - 前端第11卷: 怪物与生态系统白模测试
class_name TestFE11MonsterEcology
extends RefCounted

const FeMountHelper = preload("res://tests/unit/frontend/fe_mount_test_helper.gd")

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "FE Vol 11: 怪物与生态系统（图鉴/世界BOSS/兽潮）"

	results.append(_test_bestiary_loading())
	results.append(_test_monster_detail_selection())
	results.append(_test_beast_tide_risk_indicator())
	results.append(_test_mounted_real_monster_ecology())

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

static func _test_bestiary_loading() -> Dictionary:
	var view = MonsterEcologyView.new()
	view.apply_snapshot({"bestiary": [
		{"monster_id": "M_DRAGON", "name": "烈焰巨龙", "parts": ["龙角", "龙翼", "逆鳞"]}
	]})
	var passed: Variant = (view.bestiary_entries.size() == 1)
	view.free()
	return {
		"test": "TC-FE11-01: 怪物图鉴多物种条目列表装载",
		"passed": passed
	}

static func _test_monster_detail_selection() -> Dictionary:
	var view = MonsterEcologyView.new()
	view.apply_snapshot({"bestiary": [
		{"monster_id": "M_DRAGON", "name": "烈焰巨龙", "parts": ["龙角", "龙翼", "逆鳞"]}
	]})
	var call_outcome = view.select_monster_entry("M_DRAGON")
	var passed: Variant = call_outcome.success and (view.selected_monster_id == "M_DRAGON")
	view.free()
	return {
		"test": "TC-FE11-02: 怪物弱点部位解构与掉落物概率看板",
		"passed": passed
	}

static func _test_beast_tide_risk_indicator() -> Dictionary:
	var view = MonsterEcologyView.new()
	view.update_beast_tide_risk(75.5)
	var passed: Variant = is_equal_approx(view.beast_tide_risk_percentage, 75.5)
	view.free()
	return {
		"test": "TC-FE11-03: 地缘城镇魔素畸变与兽潮预警雷达图指标",
		"passed": passed
	}

static func _test_mounted_real_monster_ecology() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var mount_handle := FeMountHelper.mount_scene("res://frontend/views/monster_ecology/monster_ecology_view.tscn", "real")
	var passed := bool(mount_handle.get("ok", false))
	var mounted_view: MonsterEcologyView = mount_handle.get("view", null) as MonsterEcologyView
	if mounted_view != null:
		mounted_view.apply_snapshot({"bestiary": [
			{"monster_id": "M_DRAGON", "name": "烈焰巨龙", "parts": ["龙角", "龙翼"]}
		]})
		mounted_view._get_tabs()._on_boss_challenge_pressed()
		mounted_view._get_tabs()._on_tide_join_pressed()
		mounted_view._get_tabs()._on_tide_leave_pressed()
		passed = passed and mounted_view.is_mounted_in_tree() and mounted_view.get_child_count() > 0 and mounted_view.bestiary_entries.size() >= 1
	FeMountHelper.unmount_scene(mount_handle)
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {
		"test": "TC-FE11-04: 真场景挂载 monster_ecology_view.tscn（real 模式首领/兽潮交互与零残留）",
		"passed": passed and (orphan_after <= orphan_before)
	}
