# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_flow_orchestration.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 单元测试：兑换流程审计与测试体系
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_flow_orchestration 测试契约
# ==============================================================================

## TestFlowOrchestrationDomain：单元测试：兑换流程审计与测试体系
class_name TestFlowOrchestrationDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "兑换流程审计与测试体系验收"

	results.append(_test_flow_full_cycle())
	results.append(_test_duplicate_transaction())
	results.append(_test_dispatch_pending_recovery())
	results.append(_test_audit_record_traceable())
	results.append(_test_prune_retention())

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

## TC-FLOW-S4-01: 完整流转验证（判定→核销→记录→投递 DISPATCHED）
static func _test_flow_full_cycle() -> Dictionary:
	RedemptionFlowOrchestrator.reset_records()
	var request_envelope := _build_request("TX_FLOW_1", null)
	request_envelope["mailbox"] = MailboxManager.new()
	var call_outcome := RedemptionFlowOrchestrator.process_redemption(request_envelope)
	var passed: Variant = call_outcome.get("success", false) and call_outcome.get("code", "") == "OK" \
		and call_outcome.get("record_status", "") == "DISPATCHED"
	return { "test": "TC-FLOW-S4-01: 完整兑换流程流转（五阶段 DISPATCHED）", "passed": passed }

## TC-FLOW-S4-05: 同一事务键重复提交去重
static func _test_duplicate_transaction() -> Dictionary:
	RedemptionFlowOrchestrator.reset_records()
	var request_envelope := _build_request("TX_DUP_1", null)
	request_envelope["mailbox"] = MailboxManager.new()
	var first := RedemptionFlowOrchestrator.process_redemption(request_envelope)
	var second := RedemptionFlowOrchestrator.process_redemption(request_envelope)
	var passed: Variant = first.get("success", false) \
		and (not second.get("success", true)) and second.get("code", "") == "DUPLICATE_TRANSACTION"
	return { "test": "TC-FLOW-S4-05: 同一事务键重复提交去重（无双倍奖励）", "passed": passed }

## TC-FLOW-S4-06: 投递失败 DISPATCH_PENDING + 恢复重发（不重复核销）
static func _test_dispatch_pending_recovery() -> Dictionary:
	RedemptionFlowOrchestrator.reset_records()
	var request_envelope := _build_request("TX_PEND_1", null)
	request_envelope["mailbox"] = null  # 首次投递失败（无邮箱）
	var first := RedemptionFlowOrchestrator.process_redemption(request_envelope)
	var pending: bool = (not first.get("success", true)) and first.get("code", "") == "DISPATCH_PENDING"
	# 恢复：真实邮箱重发
	var retry := RedemptionFlowOrchestrator.retry_dispatch("TX_PEND_1", MailboxManager.new())
	var passed: Variant = pending and retry.get("success", false) and retry.get("code", "") == "OK"
	return { "test": "TC-FLOW-S4-06: 投递失败 DISPATCH_PENDING 恢复重发不重复核销", "passed": passed }

## TC-FLOW-S4-07: 审计记录可回溯（内部状态/邮件路径——仅供服务端）
static func _test_audit_record_traceable() -> Dictionary:
	RedemptionFlowOrchestrator.reset_records()
	var request_envelope := _build_request("TX_AUDIT_1", null)
	request_envelope["mailbox"] = MailboxManager.new()
	var call_outcome := RedemptionFlowOrchestrator.process_redemption(request_envelope)
	var record_entry := RedemptionFlowOrchestrator.get_record("TX_AUDIT_1")
	var passed: Variant = call_outcome.get("success", false) \
		and record_entry.get("status", "") == "DISPATCHED" \
		and not String(record_entry.get("mail_id", "")).is_empty()
	return { "test": "TC-FLOW-S4-07: 审计记录可回溯（状态/邮件投递留痕）", "passed": passed }

static func _build_request(transaction_identifier: String, mailbox, account_id: String = "ACC_TX_1", code: String = "KALAR_TX_TEST", registry: Dictionary = {}) -> Dictionary:
	var registry_instance := registry
	if registry_instance.is_empty():
		registry_instance = { "KALAR_TX_TEST": _build_voucher() }
	return {
		"transaction_id": transaction_identifier,
		"account_id": account_id,
		"character_level": 10,
		"voucher_code": code,
		"current_time_utc": 1000,
		"voucher_registry": registry_instance,
		"rate_limit_state": {},
		"account_history": {},
		"unique_redeemed": {},
		"eligibility_metrics": {},
		"mailbox": mailbox
	}

## TC-FLOW-S4-08: 保留窗口压缩（超限清理最旧已完成记录 + DISPATCH_PENDING 保留）
static func _test_prune_retention() -> Dictionary:
	RedemptionFlowOrchestrator.reset_records()
	var registry_instance := {}
	for slot_index in range(3):
		var entry_value := CDKeyVoucherAggregate.new("KALAR_P_%d" % slot_index, CDKeyVoucherAggregate.VoucherType.UNIVERSAL_PER_ACCOUNT, "prune%d" % slot_index)
		entry_value.reward_payload = { "gold_coins": 1, "item_templates": [] }
		registry_instance["KALAR_P_%d" % slot_index] = entry_value
	for next_slot_index in range(3):
		var request_envelope := _build_request("TX_P_%d" % next_slot_index, MailboxManager.new(), "ACC_P_%d" % next_slot_index, "KALAR_P_%d" % next_slot_index, registry_instance)
		RedemptionFlowOrchestrator.process_redemption(request_envelope)
	# 压缩到 1：最旧 TX_P_0 被清理，最新 TX_P_2 保留
	RedemptionFlowOrchestrator.prune_records(1)
	var oldest_pruned: bool = RedemptionFlowOrchestrator.get_record("TX_P_0").is_empty()
	var newest_kept: bool = RedemptionFlowOrchestrator.get_record("TX_P_2").get("status", "") == "DISPATCHED"
	# DISPATCH_PENDING 不被压缩清除
	var pend_request := _build_request("TX_P_PEND", null, "ACC_P_9", "KALAR_P_1", registry_instance)
	RedemptionFlowOrchestrator.process_redemption(pend_request)
	RedemptionFlowOrchestrator.prune_records(1)
	var pending_kept: bool = RedemptionFlowOrchestrator.get_record("TX_P_PEND").get("status", "") == "DISPATCH_PENDING"
	var passed: Variant = oldest_pruned and newest_kept and pending_kept
	return { "test": "TC-FLOW-S4-08: 保留窗口压缩（最旧清理 + pending 保留）", "passed": passed }

static func _build_voucher() -> CDKeyVoucherAggregate:
	var entry_value := CDKeyVoucherAggregate.new("KALAR_TX_TEST", CDKeyVoucherAggregate.VoucherType.UNIVERSAL_PER_ACCOUNT, "流程测试礼包")
	entry_value.reward_payload = { "mana_monocrystals": 2, "gold_coins": 10, "item_templates": [] }
	return entry_value
