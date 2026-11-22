# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_cdkey_voucher.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 24 礼包兑换码系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_cdkey_voucher 测试契约
# ==============================================================================

## TestCDKeyVoucherDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 24 礼包兑换码系统单元测试
class_name TestCDKeyVoucherDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 24: 全域礼包兑换码与凭证核销系统"

	results.append(_test_universal_and_unique_redemption())
	results.append(_test_rate_limit_and_lockout())
	results.append(_test_reward_dispatch_via_mail_equivalent())
	# 新增：投递 mail_id 唯一化 + 悬挂补偿通道
	results.append(_test_mail_id_unique_burst())
	results.append(_test_compensation_releases_stale_pending())
	# 修复回归：容量上限策略绝不逐出在锁条目
	results.append(_test_capacity_fallback_preserves_active_lockouts())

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

static func _test_universal_and_unique_redemption() -> Dictionary:
	var registry: Dictionary = {}
	var rate_limit: Dictionary = {}
	var history: Dictionary = {}
	var unique_redeemed: Dictionary = {}

	# 注册通用码与唯一码
	var entry_universal := CDKeyVoucherAggregate.new("KALAR_2026", CDKeyVoucherAggregate.VoucherType.UNIVERSAL_PER_ACCOUNT, "新年全服礼包")
	entry_universal.reward_payload["gold_coins"] = 100
	registry["KALAR_2026"] = entry_universal

	var entry_unique := CDKeyVoucherAggregate.new("TOKEN_VIP_XYZ", CDKeyVoucherAggregate.VoucherType.UNIQUE_ONE_TIME, "独家媒体码")
	entry_unique.reward_payload["mana_monocrystals"] = 10
	registry["TOKEN_VIP_XYZ"] = entry_unique

	# 账户 A 领取通用码 -> 成功
	var res1 = CDKeyRedemptionSolver.resolve_redemption("ACC_001", 1, "kalar_2026", 1000, registry, rate_limit, history, unique_redeemed)
	# 账户 A 再次领取通用码 -> 拦截 (ALREADY_REDEEMED)
	var res2 = CDKeyRedemptionSolver.resolve_redemption("ACC_001", 1, "KALAR_2026", 1001, registry, rate_limit, history, unique_redeemed)

	# 账户 A 领取唯一码 -> 成功
	var res3 = CDKeyRedemptionSolver.resolve_redemption("ACC_001", 1, "TOKEN_VIP_XYZ", 1002, registry, rate_limit, history, unique_redeemed)
	# 账户 B 尝试领取同个唯一码 -> 拦截 (ALREADY_USED_GLOBALLY)
	var res4 = CDKeyRedemptionSolver.resolve_redemption("ACC_002", 1, "TOKEN_VIP_XYZ", 1003, registry, rate_limit, history, unique_redeemed)

	var passed: Variant = res1.success and (not res2.success) and (res2.error_code == "ALREADY_REDEEMED") and res3.success and (not res4.success) and (res4.error_code == "ALREADY_USED_GLOBALLY")
	return {
		"test": "TC-CDKEY-01: 通用码防重复核销与唯一码全服作废机制",
		"passed": passed
	}

static func _test_rate_limit_and_lockout() -> Dictionary:
	var registry: Dictionary = {}
	var rate_limit: Dictionary = {}
	var history: Dictionary = {}
	var unique_redeemed: Dictionary = {}

	# 连续输错 5 次
	for slot_index in range(5):
		CDKeyRedemptionSolver.resolve_redemption("ACC_HACKER", 1, "WRONG_CODE_%d" % slot_index, 1000, registry, rate_limit, history, unique_redeemed)

	# 第 6 次请求必须被频控拦截锁定 60 秒
	var outcome_locked = CDKeyRedemptionSolver.resolve_redemption("ACC_HACKER", 1, "ANY_CODE", 1010, registry, rate_limit, history, unique_redeemed)
	var passed: Variant = (not outcome_locked.success) and (outcome_locked.error_code == "RATE_LIMITED")

	return {
		"test": "TC-CDKEY-02: 连续输错 5 次触发 60 秒频控锁定",
		"passed": passed
	}

## 修复回归（修复前容量上限策略逐出 keys()[0]，灌满表后
## 可静默解除在锁账户的防爆破锁，受害者可被立即继续爆破）：
## 表满且剩余条目全部在锁时，_record_failure 必须放弃记录新失败（fail-closed），
## 绝不逐出锁定条目；存在过期条目时 purge 腾位后新失败可正常落账。
static func _test_capacity_fallback_preserves_active_lockouts() -> Dictionary:
	var now := 100000
	var rate_limit: Dictionary = {}
	# 灌满 5000 槽：全部处于锁定窗口内（lock_until_utc > now）
	for slot_index in range(5000):
		rate_limit["ACC_LOCKED_%05d" % slot_index] = { "count": 5, "lock_until_utc": now + 3600 }

	# 新账户触发容量上限回退：purge 无过期条目可清，剩余全在锁 → 必须放弃记录、不逐出
	CDKeyRedemptionSolver._record_failure("ACC_NEW", now, rate_limit)

	var size_passed: bool = rate_limit.size() == 5000
	var not_recorded: bool = not rate_limit.has("ACC_NEW")
	# 抽查最旧条目仍存在且锁未解除（修复前 keys()[0] 即被逐出）
	var victim_passed: bool = rate_limit.has("ACC_LOCKED_00000") \
		and rate_limit["ACC_LOCKED_00000"].get("lock_until_utc", 0) == now + 3600

	# 对照组：存在已过期条目时，purge 腾位后新失败可正常落账（不误伤正常路径）
	var rate_limit2: Dictionary = {}
	for next_slot_index in range(4999):
		rate_limit2["ACC_OLD_%05d" % next_slot_index] = { "count": 1, "lock_until_utc": now - 1 }
	rate_limit2["ACC_KEEP"] = { "count": 5, "lock_until_utc": now + 3600 }
	CDKeyRedemptionSolver._record_failure("ACC_RECORDED", now, rate_limit2)
	var recorded_passed: bool = rate_limit2.size() == 2 and rate_limit2.has("ACC_RECORDED") \
		and rate_limit2.has("ACC_KEEP")

	var passed: bool = size_passed and not_recorded and victim_passed and recorded_passed
	return {
		"test": "TC-CDKEY-03: 频控容量上限绝不逐出在锁条目（防爆破锁回归）",
		"passed": passed
	}

static func _test_reward_dispatch_via_mail_equivalent() -> Dictionary:
	var mailbox := MailboxManager.new()
	var payload := {
		"gold_coins": 50,
		"mana_monocrystals": 3,
		"silver_coins": 20,
		"copper_coins": 100,
		"item_templates": [
			{ "template_id": "KALAR:CONSUM:ALCHEMY:POTION_MANA", "name": "生命药水" }
		]
	}

	var call_outcome := VoucherDispatchPipeline.dispatch_rewards_via_mail(payload, mailbox, "ACC_DIRECT_TEST")
	var mail: MailItemAggregate = mailbox.get_mail_by_id(str(call_outcome.get("mail_id", "")))

	var mail_passed: bool = mail != null \
		and mail.attachment_gold == 50 \
		and mail.attachment_crystals == 3 \
		and mail.attachment_silver == 20 \
		and mail.attachment_copper == 100 \
		and mail.attachment_items.size() == 1 \
		and str(mail.attachment_items[0].get("template_id", "")) == "KALAR:CONSUM:ALCHEMY:POTION_MANA"

	# 空信箱或空账号拒绝
	var bad_box = VoucherDispatchPipeline.dispatch_rewards_via_mail(payload, null, "ACC_DIRECT_TEST")
	var bad_account = VoucherDispatchPipeline.dispatch_rewards_via_mail(payload, mailbox, "")
	var reject_passed: bool = (not bad_box.get("success", true)) and (not bad_account.get("success", true))

	var passed: bool = call_outcome.get("success", false) and call_outcome.get("has_attachment", false) and mail_passed and reject_passed
	return {
		"test": "TC-CDKEY-03: 礼包奖励经邮件发放等价断言（附件字段与防错卫语句）",
		"passed": passed
	}

## 默认 mail_id 走唯一 ID 生成器——同秒连续发放不得碰撞
static func _test_mail_id_unique_burst() -> Dictionary:
	var mailbox := MailboxManager.new()
	var payload := { "gold_coins": 1 }
	var ids: Dictionary = {}
	var all_passed := true
	for slot_index in range(10):
		var case_outcome = VoucherDispatchPipeline.dispatch_rewards_via_mail(payload, mailbox, "ACC_BURST")
		if not case_outcome.get("success", false):
			all_passed = false
			break
		ids[str(case_outcome.get("mail_id", ""))] = true
	var passed: Variant = all_passed and ids.size() == 10 and mailbox.stored_mails.size() == 10
	return {
		"test": "TC-CDKEY-04: 默认 mail_id 同秒连发唯一（防时间戳碰撞）",
		"passed": passed
	}

## 投递失败进入 DISPATCH_PENDING 后，补偿通道超时重试、
## 重试达上限回滚核销（码 RELEASED 可重新领取）——防止「码已烧、奖励永失」悬挂
static func _test_compensation_releases_stale_pending() -> Dictionary:
	RedemptionFlowOrchestrator.reset_records()
	var registry: Dictionary = {}
	var rate_limit: Dictionary = {}
	var history: Dictionary = {}
	var unique_redeemed: Dictionary = {}
	var entry_value := CDKeyVoucherAggregate.new("KALAR_COMP", CDKeyVoucherAggregate.VoucherType.UNIVERSAL_PER_ACCOUNT, "补偿测试码")
	entry_value.reward_payload["gold_coins"] = 50
	registry["KALAR_COMP"] = entry_value

	# 投递环境缺失（mailbox=null）→ 核销已发生但投递失败 → DISPATCH_PENDING
	var request_envelope := {
		"transaction_id": "TX_COMP_1",
		"account_id": "ACC_01",
		"character_level": 1,
		"voucher_code": "KALAR_COMP",
		"current_time_utc": 1000,
		"voucher_registry": registry,
		"rate_limit_state": rate_limit,
		"account_history": history,
		"unique_redeemed": unique_redeemed,
		"mailbox": null
	}
	var call_outcome = RedemptionFlowOrchestrator.process_redemption(request_envelope)
	var pending_passed: Variant = (not call_outcome.success) and call_outcome.code == "DISPATCH_PENDING" \
		and entry_value.current_global_redemptions == 1
	var record_entry = RedemptionFlowOrchestrator.get_record("TX_COMP_1")
	var record_passed = record_entry.get("status", "") == "DISPATCH_PENDING" and int(record_entry.get("retry_count", -1)) == 0

	# 三轮到期重试（mailbox 恒 null → 每次失败并 +1 重试计数、冷却刷新）
	compensate(2000, registry, unique_redeemed, history) # 0→1
	compensate(2200, registry, unique_redeemed, history) # 1→2
	compensate(2400, registry, unique_redeemed, history) # 2→3
	# 第四轮：重试达上限 → 回滚核销 RELEASED + 记录清除
	var rel: Variant = compensate(2600, registry, unique_redeemed, history)
	var release_passed = rel.get("released", 0) == 1 \
		and entry_value.current_global_redemptions == 0 \
		and RedemptionFlowOrchestrator.get_record("TX_COMP_1").is_empty()

	# 码已释放：同一账户可再次成功领取
	var res2 = CDKeyRedemptionSolver.resolve_redemption("ACC_01", 1, "KALAR_COMP", 3000, registry, rate_limit, history, unique_redeemed)
	var passed: Variant = pending_passed and record_passed and release_passed and res2.success
	return {
		"test": "TC-CDKEY-05: 悬挂补偿通道（超时重试达上限回滚核销、码可重新领取）",
		"passed": passed
	}

## 执行测试补偿回调
static func compensate(now: int, registry: Dictionary, unique: Dictionary, account_history: Dictionary) -> Dictionary:
	return RedemptionFlowOrchestrator.compensate_stale_pending(now, null, registry, unique, account_history)
