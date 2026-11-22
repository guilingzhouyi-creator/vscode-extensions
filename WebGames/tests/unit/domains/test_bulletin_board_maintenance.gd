# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_bulletin_board_maintenance.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 41 登录告示板与维护系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_bulletin_board_maintenance 测试契约
# ==============================================================================

## TestBulletinBoardMaintenanceDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 41 登录告示板与维护系统单元测试
class_name TestBulletinBoardMaintenanceDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 41: 登录告示板与服务器维护闸门系统"

	results.append(_test_maintenance_gatekeeper_blocking())
	results.append(_test_gm_account_maintenance_bypass())
	results.append(_test_announcement_cards_priority_sorting())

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

static func _test_maintenance_gatekeeper_blocking() -> Dictionary:
	var board := BulletinBoardAggregate.new()
	BulletinPushPipeline.set_maintenance(board, true, 1800, 1000, "2.0 大版本更新维护中")

	# 普通玩家在 1000 时间尝试登录 -> 拦截 (ERR_SERVER_MAINTENANCE)
	var call_outcome = BulletinBoardSolver.check_login_permission(board, false, 1000)
	var passed: Variant = (not call_outcome.allow_login) and (call_outcome.error_code == "ERR_SERVER_MAINTENANCE") and (call_outcome.remain_seconds == 1800)

	return {
		"test": "TC-BULLETIN-01: 服务器维护模式下普通玩家登录强阻断与倒计时",
		"passed": passed
	}

static func _test_gm_account_maintenance_bypass() -> Dictionary:
	var board := BulletinBoardAggregate.new()
	BulletinPushPipeline.set_maintenance(board, true, 3600, 1000)

	# GM 账户尝试登录 -> 允许放行
	var call_outcome = BulletinBoardSolver.check_login_permission(board, true, 1000)
	var passed: Variant = call_outcome.allow_login

	return {
		"test": "TC-BULLETIN-02: 管理员 GM 账号维护白名单特权放行验证",
		"passed": passed
	}

static func _test_announcement_cards_priority_sorting() -> Dictionary:
	var board := BulletinBoardAggregate.new()
	var card_low := BulletinBoardAggregate.BulletinCardDTO.new("C_LOW", 50, "常规活动", "内容")
	var card_high := BulletinBoardAggregate.BulletinCardDTO.new("C_HIGH", 900, "紧急热补丁", "内容")
	var card_mid := BulletinBoardAggregate.BulletinCardDTO.new("C_MID", 200, "开服福利", "内容")

	board.add_card(card_low)
	board.add_card(card_high)
	board.add_card(card_mid)

	var passed: Variant = (board.announcement_cards.size() == 3) and \
				 (board.announcement_cards[0].card_id == "C_HIGH") and \
				 (board.announcement_cards[1].card_id == "C_MID") and \
				 (board.announcement_cards[2].card_id == "C_LOW")

	return {
		"test": "TC-BULLETIN-03: 公告卡片集合动态优先级权重降序排序",
		"passed": passed
	}
