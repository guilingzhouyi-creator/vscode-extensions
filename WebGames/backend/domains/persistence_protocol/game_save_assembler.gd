# ==============================================================================
# 模块归属: 业务领域层 (Domains · 治理、权限与持久化集群 (Governance & Persistence))
# 文件路径: res://backend/domains/persistence_protocol/game_save_assembler.gd
# 架构定位: Domain Logic Component
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# infrastructure.persistence.json | 信号: EventBus 领域广播
# 职责说明: 以 config/infrastructure/domains.json 领域清单为唯一事实来源，把各领域 聚合的 serialize() 产物按清单顺序组装成
# SaveManager 的 payload.data， 读取时校验 format_version、经迁移链后回写各领域静态 deserialize。 清单顺序输出保证 data
# 键序稳定——这是存档 SHA-256 字节稳定的前提。  扩展约定（新增可存档领域 = 三步，零改动扩散到本文件）: 1. 领域聚合实现实例方法 serialize() ->
# Dictionary； 2. 领域类实现静态方法 deserialize(data: Dictionary)； 3. 调用方把聚合实例注册进 providers、把
# Callable(ItemEntity, "deserialize") 形态的静态反序列化器注册进 consumers。 未注册的领域自然不参与存档；providers 中注册但聚合缺
# serialize 的记入 skipped。
# 退出语义与设计依据: 业务域第一性原理 / 存档清单组装与链式迁移规范
# ==============================================================================

## GameSaveAssembler：Domain Logic Component
class_name GameSaveAssembler extends RefCounted

## 逐版本迁移注册表：键 = 来源版本号，值 = { "to": 目标版本, "fn": Callable }。
## v1 全域同版为空表；未来升版在此登记迁移函数即可，读取路径无需改动。
static var _migrations: Dictionary = {}

## 注册从源版本到目标版本的存档迁移变换器
static func register_migration(from_version: String, to_version: String, migrate: Callable) -> void:
	_migrations[from_version] = {"to": to_version, "fn": migrate}

## 检查是否存在从源版本到目标版本的迁移规则
static func has_migration(from_version: String) -> bool:
	if from_version.is_empty():
		return false
	return _migrations.has(from_version)

## 获取指定版本间迁移变换的处理函数
static func get_migration(from_version: String) -> Dictionary:
	return _migrations.get(from_version, {})

## 组装 payload.data：按清单顺序收集已注册领域的 serialize() 产物。
## providers: { 领域 id -> 聚合实例（须实现 serialize()） }；未注册领域自然排除。
## 返回 { "data": Dictionary（可直接作 SaveManager.save_game 的 payload["data"]）,
##        "saved": 已收集领域, "skipped": 注册但缺 serialize 的领域 }
static func build_save_payload(providers: Dictionary) -> Dictionary:
	var assembled_domains_payload: Dictionary = {}
	var saved: Array[String] = []
	var skipped: Array[String] = []
	for entry in _manifest_entries():
		var domain_id: String = String(entry.get("id", ""))
		if not providers.has(domain_id):
			continue
		var domain_aggregate: Variant = providers[domain_id]
		if domain_aggregate == null or not domain_aggregate.has_method("serialize"):
			skipped.append(domain_id)
			continue
		assembled_domains_payload[domain_id] = domain_aggregate.serialize()
		saved.append(domain_id)
	return {"data": assembled_domains_payload, "saved": saved, "skipped": skipped}

## 回写存档数据：按清单顺序调用各领域静态 deserialize（经 Callable 统一形态）。
## consumers: { 领域 id -> Callable }，如 Callable(ItemEntity, "deserialize")。
## 返回 { "restored": {领域 id -> 实例}, "missing": 存档有数据但未注册的领域,
##        "skipped": 注册了但反序列化返回 null 的领域 }
static func apply_save_data(domains_payload: Dictionary, consumers: Dictionary) -> Dictionary:
	var restored: Dictionary = {}
	var missing: Array[String] = []
	var skipped: Array[String] = []
	# 按清单顺序逐域校验消费者回调并执行反序列化还原
	for entry in _manifest_entries():
		var domain_id: String = String(entry.get("id", ""))
		if not domains_payload.has(domain_id):
			continue
		if not consumers.has(domain_id):
			missing.append(domain_id)
			continue
		var deserializer: Variant = consumers[domain_id]
		if not deserializer is Callable:
			skipped.append(domain_id)
			continue
		var restored_object: Variant = (deserializer as Callable).call(domains_payload[domain_id])
		if restored_object == null:
			skipped.append(domain_id)
			continue
		restored[domain_id] = restored_object
	return {"restored": restored, "missing": missing, "skipped": skipped}

## 存档版本校验与链式迁移：将 save_version 迁移到当前配置版本。
## 缺失 save_version 严格拒绝（MISSING_SAVE_VERSION）；异版且无迁移链 → 明确不兼容并给出 error_code。
## 返回 { "compatible": bool, "version": 最终版本, "data": 处理后数据 [, "error_code"] }
static func migrate_save_data(save_payload: Dictionary, save_version: String) -> Dictionary:
	var current: String = GameConfig.get_string("infrastructure.persistence", "format_version", "1.0.0")
	if save_version.is_empty():
		return {"compatible": false, "version": "", "data": save_payload, "error_code": "MISSING_SAVE_VERSION"}
	if save_version == current:
		return {"compatible": true, "version": current, "data": save_payload}
	var working: Dictionary = save_payload
	var current_version: String = save_version
	var visited: Array[String] = []
	while current_version != current:
		if visited.has(current_version):
			return {"compatible": false, "version": current_version, "data": working, "error_code": "MIGRATION_CYCLE"}
		visited.append(current_version)
		if not _migrations.has(current_version):
			return {"compatible": false, "version": current_version, "data": working, "error_code": "NO_MIGRATION_PATH"}
		var step: Dictionary = _migrations[current_version]
		working = step["fn"].call(working)
		current_version = String(step["to"])
	return {"compatible": true, "version": current, "data": working}

## 装配差集校验：按清单检查 providers 注册但 consumers 缺失（或
## 非 Callable）的领域差集——差集非空视为装配不平衡（未注册领域不能静默丢失）。
## 返回 { "balanced": bool, "providers_without_consumer": Array[String],
##        "registered_count": int, "unregistered_ids": Array[String] }
static func validate_registration(providers: Dictionary, consumers: Dictionary) -> Dictionary:
	var providers_without_consumer: Array[String] = []
	var registered_count: int = 0
	for entry in _manifest_entries():
		var domain_id: String = String(entry.get("id", ""))
		if not providers.has(domain_id):
			continue
		registered_count += 1
		var consumer: Variant = consumers.get(domain_id)
		if consumer == null or not (consumer is Callable):
			providers_without_consumer.append(domain_id)
	return {
		"balanced": providers_without_consumer.is_empty(),
		"providers_without_consumer": providers_without_consumer,
		"registered_count": registered_count,
		"unregistered_ids": providers_without_consumer
	}

## 清单条目（只读 domains.json 的 domains 数组；读取失败返回空数组即全域跳过）
static func _manifest_entries() -> Array:
	return GameConfig.get_array("infrastructure.domains", "domains", [])


## 存档旧前缀 UID 审计器：只读递归扫描 payload 中实例物品 item_uid 的
## 非配置自定义前缀（如 LGC_）残留数量并返回迁移完成标记。
static func audit_legacy_uid(save_payload: Dictionary, custom_prefixes: Array = ["LGC_"]) -> Dictionary:
	var prefixes: Array = custom_prefixes
	var report: Dictionary = {"total_instances": 0, "legacy_uid_count": 0, "legacy_prefixes": prefixes, "legacy_samples": []}
	_scan_uid_node(save_payload, prefixes, report)
	report["migration_complete"] = int(report["legacy_uid_count"]) == 0
	return report

## 判断物品 UID 是否命中任一待迁移自定义前缀
static func _has_legacy_prefix(uid: String, prefixes: Array) -> bool:
	for prefix in prefixes:
		if uid.begins_with(String(prefix)):
			return true
	return false

## 统计单个物品字典的 UID 实例数并记录前 5 条命中样本
static func _inspect_item_uid_entry(item_payload: Dictionary, prefixes: Array, report: Dictionary) -> void:
	if not item_payload.has("item_uid"):
		return
	report["total_instances"] = int(report["total_instances"]) + 1
	var uid: String = String(item_payload.get("item_uid", ""))
	if not _has_legacy_prefix(uid, prefixes):
		return
	report["legacy_uid_count"] = int(report["legacy_uid_count"]) + 1
	var samples: Array = report["legacy_samples"] as Array
	if samples.size() < 5:
		samples.append(uid)

## 递归扫描：含 item_uid 键的字典计一实例；前缀命中计一条旧前缀（样本截前 5 条）
static func _scan_uid_node(node: Variant, prefixes: Array, report: Dictionary) -> void:
	if node is Dictionary:
		var node_payload: Dictionary = node
		_inspect_item_uid_entry(node_payload, prefixes, report)
		for child_entry in node_payload.values():
			_scan_uid_node(child_entry, prefixes, report)
	elif node is Array:
		for child_entry in node:
			_scan_uid_node(child_entry, prefixes, report)
