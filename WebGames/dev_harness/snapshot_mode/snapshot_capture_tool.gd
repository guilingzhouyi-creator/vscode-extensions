# ==============================================================================
# 模块归属: 测试与工程化工具层 (Dev Harness · 快照测试工程模式)
# 文件路径: res://dev_harness/snapshot_mode/snapshot_capture_tool.gd
# 架构定位: Runtime Snapshot Extractor & Serializer
# 依赖与触发: 触发方: 测试用例 / 开发者指令 | 上游: GameBootstrap, DAL | 下游: TestSnapshotBundleDTO, JSON
# 职责说明: 提供运行时全域内存状态抓取能力，封装为标准化 DTO 并支持 JSON 文件导出与导入。
# 退出语义与设计依据: 导出返回布尔值，导入失败返回 null | 设计依据: 业务域第一性原理与快照测试规范
# ==============================================================================

## SnapshotCaptureTool：运行时权威状态抓取与 JSON 导出工具
class_name SnapshotCaptureTool
extends RefCounted

## 抓取当前全域状态为快照 DTO（非 Debug/Test 环境强行熔断返回空对象）
static func capture_current_state(snapshot_id: String, description: String = "", custom_context: RefCounted = null) -> TestSnapshotBundleDTO:
	if not SnapshotEnvironmentGuard.is_injection_permitted():
		return null
	var bundle := TestSnapshotBundleDTO.new()
	bundle.snapshot_id = snapshot_id
	bundle.description = description if not description.is_empty() else snapshot_id
	bundle.timestamp_utc = int(Time.get_unix_time_from_system())

	# 1. 优先从活动会话上下文汲取字段
	var active_context: RefCounted = custom_context if custom_context != null else SnapshotInjectionSolver.get_active_context()
	if active_context != null:
		_capture_from_context(bundle, active_context)

	# 2. 融合当前活动实体最新数值（若有活动注入）
	_capture_from_live_entities(bundle)

	# 3. 融合底层 DAL 数据提供者载荷
	var payload := SaveDataAccessLayer.build_save_payload()
	var save_domains: Dictionary = payload.get("data", {})
	if not save_domains.is_empty():
		_capture_from_dal_payload(bundle, save_domains)

	return bundle

static func _capture_from_context(bundle: TestSnapshotBundleDTO, active_context: RefCounted) -> void:
	bundle.account_id = active_context.account_id
	bundle.session_token = active_context.session_token
	bundle.username = active_context.username
	bundle.world_id = active_context.current_world_id
	bundle.slot_id = active_context.current_slot_id
	bundle.character_id = active_context.character_id
	bundle.character_name = active_context.character_name
	bundle.race_id = active_context.race_id
	bundle.gender = active_context.gender
	if not active_context.wallet_snapshot.is_empty():
		for wallet_key in active_context.wallet_snapshot.keys():
			bundle.wallet_data[wallet_key] = active_context.wallet_snapshot[wallet_key]
	if not active_context.physiology_snapshot.is_empty():
		for physiology_key in active_context.physiology_snapshot.keys():
			bundle.physiology_data[physiology_key] = active_context.physiology_snapshot[physiology_key]

static func _capture_from_live_entities(bundle: TestSnapshotBundleDTO) -> void:
	var live_wallet: CharacterWalletEntity = SnapshotInjectionSolver.get_active_wallet()
	if live_wallet != null:
		bundle.wallet_data["gold"] = live_wallet.gold
		bundle.wallet_data["copper"] = live_wallet.copper
		bundle.wallet_data["silver"] = live_wallet.silver
		bundle.wallet_data["platinum"] = live_wallet.platinum
		bundle.wallet_data["mana_monocrystals"] = live_wallet.mana_monocrystals

	var live_physiology: CharacterPhysiologySheet = SnapshotInjectionSolver.get_active_physiology()
	if live_physiology != null and not live_physiology.race_id.is_empty():
		bundle.race_id = live_physiology.race_id

static func _capture_from_dal_payload(bundle: TestSnapshotBundleDTO, save_domains: Dictionary) -> void:
	var account_section: Dictionary = save_domains.get("account", {})
	if not account_section.is_empty():
		bundle.account_id = String(account_section.get("account_id", bundle.account_id))
		bundle.username = String(account_section.get("username", bundle.username))
		bundle.world_id = String(account_section.get("active_world_slot", bundle.world_id))
		bundle.slot_id = String(account_section.get("active_slot_id", bundle.slot_id))

	var character_section: Dictionary = save_domains.get("character_creation", {})
	if not character_section.is_empty():
		bundle.character_id = String(character_section.get("character_id", bundle.character_id))
		bundle.character_name = String(character_section.get("character_name", bundle.character_name))
		bundle.race_id = String(character_section.get("selected_race_id", bundle.race_id))
		bundle.gender = String(character_section.get("selected_gender", bundle.gender))
		bundle.level = int(character_section.get("level", bundle.level))
		var raw_attributes: Variant = character_section.get("attributes", {})
		if raw_attributes is Dictionary:
			bundle.attributes = (raw_attributes as Dictionary).duplicate(true)

	var physiology_section: Dictionary = save_domains.get("lifecycle_physiology", {})
	if not physiology_section.is_empty():
		for physiology_key in physiology_section.keys():
			bundle.physiology_data[physiology_key] = physiology_section[physiology_key]

	var wallet_data: Dictionary = save_domains.get("currency_economy", {})
	if not wallet_data.is_empty():
		for wallet_key in wallet_data.keys():
			bundle.wallet_data[wallet_key] = wallet_data[wallet_key]

	var inventory_section: Dictionary = save_domains.get("inventory", {})
	var items: Variant = inventory_section.get("items", [])
	if items is Array:
		bundle.inventory_items = (items as Array).duplicate(true)

	var navigation_section: Dictionary = save_domains.get("world_navigation", {})
	if not navigation_section.is_empty():
		bundle.location_name = String(navigation_section.get("current_location_name", bundle.location_name))
		bundle.coordinates_x = float(navigation_section.get("coordinates_x", bundle.coordinates_x))
		bundle.coordinates_y = float(navigation_section.get("coordinates_y", bundle.coordinates_y))

	var quest_data: Dictionary = save_domains.get("quest_causality", {})
	if not quest_data.is_empty():
		bundle.quest_dag_state = quest_data.duplicate(true)

	var standard_keys := [
		"account", "character_creation", "lifecycle_physiology",
		"currency_economy", "inventory", "world_navigation", "quest_causality"
	]
	for domain_key in save_domains.keys():
		if not standard_keys.has(domain_key):
			bundle.domain_extensions[domain_key] = save_domains[domain_key]

## 抓取并输出为格式化 JSON 字符串
static func capture_to_json_string(snapshot_id: String, description: String = "", custom_context = null) -> String:
	var bundle := capture_current_state(snapshot_id, description, custom_context)
	return JSON.stringify(bundle.to_dict(), "\t")

## 将快照保存为磁盘文件（强制环境守卫、沙箱路径校验并脱敏会话凭据）
static func save_snapshot_to_file(bundle: TestSnapshotBundleDTO, file_path: String) -> bool:
	if not SnapshotEnvironmentGuard.is_injection_permitted():
		return false
	if bundle == null or file_path.is_empty():
		return false
	if file_path.contains("..") or not (file_path.begins_with("user://") or file_path.begins_with("res://tests/")):
		return false
	var payload_map := bundle.to_dict()
	payload_map["session_token"] = LogConstants.DEFAULT_MASK_REPLACEMENT if not String(payload_map.get("session_token", "")).is_empty() else ""
	var content := JSON.stringify(payload_map, "\t")
	var file := FileAccess.open(file_path, FileAccess.WRITE)
	if file == null:
		return false
	file.store_string(content)
	var file_error := file.get_error()
	file.close()
	return file_error == OK
