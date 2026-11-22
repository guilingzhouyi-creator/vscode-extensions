# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/mail_system/mail_delivery_pipeline.gd
# 架构定位: Business Pipeline / Transaction Safe Orchestrator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: inventory | 配置:
# config/domains/mail_system.json | 信号: EventBus 领域广播
# 职责说明: 一键提取邮件附件、随身背包满仓安全保护（未提取附件安全留存）； 附件物品发放走物品注册表三元组（template_id 必填为已登记 canonical_id，
# 未登记附件不可提取，安全留存于邮件等待数据补全后重试）。
# 退出语义与设计依据: 业务域第一性原理 / 架构设计规范
# ==============================================================================

## MailDeliveryPipeline：Business Pipeline / Transaction Safe Orchestrator
class_name MailDeliveryPipeline
extends RefCounted

static var _claimed_results: Dictionary = {}

## 幂等缓存键：复合键 = 收件人账户 + "::" + mail_id，防止不同账户同 mail_id 发生缓存串读。
static func _claim_cache_key(mail: MailItemAggregate) -> String:
	return "%s::%s" % [mail.recipient_account_id, mail.mail_id]

## 领取指定单个邮件的附件奖励
static func claim_single_mail(
	mail: MailItemAggregate,
	wallet: CharacterWalletEntity,
	inventory: WearableInventoryAggregate,
	catalog: ItemRegistryCatalog,
	library: AccountItemLibrary = null
) -> Dictionary:
	if mail == null or wallet == null or inventory == null or catalog == null or mail.mail_id.is_empty():
		return {"success": false, "error_code": "MISSING_CONTEXT"}
	if _claimed_results.has(_claim_cache_key(mail)):
		return _claimed_results[_claim_cache_key(mail)]
	if not mail.has_unclaimed_attachment():
		return {
			"success": false,
			"error_code": "NO_UNCLAIMED_ATTACHMENT",
			"error_message": _msg("no_attachment"),
			"claimed_gold": 0,
			"claimed_crystals": 0,
			"claimed_items_count": 0
		}

	var claimed_gold: Variant = mail.attachment_gold
	var claimed_crystals: Variant = mail.attachment_crystals
	var claimed_silver: Variant = mail.attachment_silver
	var claimed_copper: Variant = mail.attachment_copper

	var remaining_items: Array[Dictionary] = []
	var claimed_items_count: int = 0

	var inventory_snapshot := inventory.snapshot()
	var mail_items_snapshot := mail.attachment_items.duplicate(true)
	var max_item_quantity: int = GameConfig.get_int("domains.inventory", "transaction/max_item_quantity", 1000)
	for attachment_entry in mail.attachment_items:
		# 注册表三元组发放：template_id 必填且须为已登记 canonical_id，
		# 未登记附件不可提取（数据错误安全留存，等待数据补全后重试）
		var item_id := str(attachment_entry.get("template_id", ""))
		var item_count := int(attachment_entry.get("count", 1))
		if item_count <= 0 or item_count > max_item_quantity:
			inventory.restore(inventory_snapshot)
			mail.attachment_items = mail_items_snapshot
			return {"success": false, "error_code": "INVALID_ATTACHMENT_COUNT"}
		var prototype: Variant = catalog.get_prototype(item_id)
		if prototype == null:
			remaining_items.append(attachment_entry)
			continue
		var display_name := str(attachment_entry.get("name", _msg("attachment_item")))
		var delivered_count := _deliver_items(prototype, display_name, item_id, item_count, mail.mail_id, inventory, library, catalog)
		claimed_items_count += delivered_count
		if delivered_count < item_count:
			var remaining: Dictionary = {
				"template_id": item_id,
				"count": item_count - delivered_count,
				"name": display_name
			}
			remaining_items.append(remaining)
	var wallet_result := wallet.apply_transaction({
		"gold": claimed_gold,
		"mana_monocrystals": claimed_crystals,
		"silver": claimed_silver,
		"copper": claimed_copper
	})
	if not wallet_result.get("success", false):
		inventory.restore(inventory_snapshot)
		mail.attachment_items = mail_items_snapshot
		return {"success": false, "error_code": wallet_result.get("error_code", "CLAIM_NOT_ATOMIC")}
	mail.attachment_gold = 0
	mail.attachment_crystals = 0
	mail.attachment_silver = 0
	mail.attachment_copper = 0

	mail.attachment_items = remaining_items

	# 如果所有物品与货币都已领完
	if mail.attachment_items.is_empty() and mail.attachment_gold == 0 and mail.attachment_crystals == 0 and mail.attachment_silver == 0 and mail.attachment_copper == 0:
		mail.status = MailItemAggregate.MailStatus.READ_CLAIMED
	else:
		mail.status = MailItemAggregate.MailStatus.READ_UNCLAIMED

	var claim_result := {
		"success": true,
		"error_code": "OK",
		"claimed_gold": claimed_gold,
		"claimed_crystals": claimed_crystals,
		"claimed_items_count": claimed_items_count,
		"remaining_items_count": remaining_items.size()
	}
	if mail.status == MailItemAggregate.MailStatus.READ_CLAIMED:
		_claimed_results[_claim_cache_key(mail)] = claim_result.duplicate(true)
		# 有界保留：超容量按插入序裁剪最旧记录（内存有界，防无限增长；单次快照裁剪）
		FifoBudget.trim_oldest(_claimed_results, GameConfig.get_int("infrastructure.admin", "idempotency/max_records", 1000))
	return claim_result

## 一键领取所有未领邮件的附件奖励
static func claim_all_mails(
	mailbox: MailboxManager,
	wallet: CharacterWalletEntity,
	inventory: WearableInventoryAggregate,
	catalog: ItemRegistryCatalog,
	library: AccountItemLibrary = null
) -> Dictionary:
	var total_gold := 0
	var total_crystals := 0
	var total_items := 0
	var mails_processed := 0

	# 遍历信箱内含未领附件的邮件，依次委托单封领取并累加已发放资源计数
	for mail in mailbox.stored_mails:
		if mail.has_unclaimed_attachment():
			var claim_result := claim_single_mail(mail, wallet, inventory, catalog, library)
			if claim_result.success:
				total_gold += claim_result.claimed_gold
				total_crystals += claim_result.claimed_crystals
				total_items += claim_result.claimed_items_count
				mails_processed += 1

	return {
		"success": true,
		"mails_processed": mails_processed,
		"total_gold": total_gold,
		"total_crystals": total_crystals,
		"total_items": total_items
	}

## 逐件实例化并向背包发放附件物品，返回实际成功发放件数
static func _deliver_items(
	prototype: ItemRegistryCatalog.ItemPrototypeTemplate,
	display_name: String,
	item_id: String,
	item_count: int,
	mail_id: String,
	inventory: WearableInventoryAggregate,
	library: AccountItemLibrary,
	catalog: ItemRegistryCatalog
) -> int:
	var delivered_count := 0
	for item_index in range(item_count):
		var attached_item := ItemInstanceFactory.build_instance(prototype, display_name, "MAIL_")
		if not inventory.add_item(attached_item):
			break
		delivered_count += 1
		if library != null:
			ItemStatisticsSolver.record_item_event(library, ItemStatisticsSolver.EVENT_ITEM_GRANTED, item_id, 1, catalog, null, {
				"uid": attached_item.item_uid,
				"transaction_id": mail_id,
				"rule_id": "rule_mail_claim"
			})
	return delivered_count

# ==============================================================================
# 配置读取
# ==============================================================================

## 读取邮件领域本地化提示文案
static func _msg(key: String) -> String:
	return GameConfig.msg("mail_system", key)
