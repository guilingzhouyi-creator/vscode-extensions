# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/contract_registry/contract_registry_index.gd
# 架构定位: Domain Registry / Specification Catalog
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/contract_registry.json | 信号: EventBus 领域广播
# 职责说明: 集中加载、持有并提供全域 46 域 ↔ 17 视图契约条目的只读检索与审计接口
# 退出语义与设计依据: 业务域第一性原理 / 契约注册表架构规范
# ==============================================================================

## ContractRegistryIndex：Domain Registry / Specification Catalog
class_name ContractRegistryIndex
extends RefCounted

const EntryClass = preload("res://backend/domains/contract_registry/contract_registry_entry.gd")

const DOMAIN_NAME: String = "contract_registry_index"

const SUPPORTED_SCHEMA_VERSION: int = 1
const CONTRACT_CONFIG_PATH_PRIMARY: String = "res://config/infrastructure/contracts.json"
const CONTRACT_TABLE_NAME: String = "infrastructure.contracts"

static var _instance: ContractRegistryIndex = null
static var _entries: Array = []
static var _loaded: bool = false
static var _schema_version: int = 0
static var _infra_domains: Array[String] = []
static var _reverse_orphans: Array[Dictionary] = []
# 预建多键索引（Inv-CP-6）：装载期构建，查询 O(1)，避免热路径全表线性扫描
static var _by_id: Dictionary = {}
static var _by_domain: Dictionary = {}
static var _by_view: Dictionary = {}
static var _by_domain_view: Dictionary = {}
static var _by_endpoint: Dictionary = {}


## 单例访问（懒加载：首次调用触发 ensure_loaded 装载契约配置）
static func get_instance() -> ContractRegistryIndex:
	ensure_loaded()
	return _instance


## 懒加载确保已装载（幂等）：首次调用实例化并经 _load_from_config 读取契约配置
static func ensure_loaded() -> void:
	if _loaded and _instance != null:
		return
	_instance = ContractRegistryIndex.new()
	_instance._load_from_config()


## 读取契约配置文件文本（固化单一真源 CONTRACT_CONFIG_PATH_PRIMARY）
func _read_config_file_text() -> String:
	var path := CONTRACT_CONFIG_PATH_PRIMARY
	if not FileAccess.file_exists(path):
		ErrorReporter.emit_error(DOMAIN_NAME, "CONFIG_FILE_NOT_FOUND", SystemBaseMessages.format(SystemBaseMessages.MSG_CONTRACT_CONFIG_NOT_FOUND, {"path": path}))
		return ""

	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		ErrorReporter.emit_error(DOMAIN_NAME, "CONFIG_FILE_READ_FAIL", SystemBaseMessages.format(SystemBaseMessages.MSG_CONTRACT_CONFIG_READ_FAIL, {"path": path}))
		return ""

	var text := file.get_as_text()
	file.close()
	return text

## 解析 JSON 字符串并断言字典根节点
func _parse_json_dict(text: String) -> Dictionary:
	var json := JSON.new()
	var parse_error := json.parse(text)
	if parse_error != OK:
		ErrorReporter.emit_error(DOMAIN_NAME, "CONFIG_JSON_PARSE_FAIL", SystemBaseMessages.format(SystemBaseMessages.MSG_CONTRACT_JSON_PARSE_FAIL, {"error": json.get_error_message()}))
		return {}

	var parsed_payload: Variant = json.get_data()
	if not (parsed_payload is Dictionary):
		ErrorReporter.emit_error(DOMAIN_NAME, "CONFIG_ROOT_NOT_DICT", SystemBaseMessages.MSG_CONTRACT_ROOT_NOT_DICT)
		return {}

	return parsed_payload as Dictionary

## 解包契约各分段结构并重建预建索引
func _unpack_registry_sections(registry_dictionary: Dictionary) -> bool:
	# 1. 校验 Schema 版本号与读取 INFRA 豁免域清单
	_schema_version = int(registry_dictionary.get("$schema_version", 0))
	if _schema_version != SUPPORTED_SCHEMA_VERSION:
		ErrorReporter.emit_error(DOMAIN_NAME, "CONFIG_SCHEMA_UNSUPPORTED", SystemBaseMessages.format(SystemBaseMessages.MSG_CONTRACT_SCHEMA_UNSUPPORTED, {"version": _schema_version, "expected": SUPPORTED_SCHEMA_VERSION}))
		return false

	var raw_infra: Variant = registry_dictionary.get("infra_domains", [])
	if raw_infra is Array:
		for raw_domain in raw_infra:
			_infra_domains.append(String(raw_domain))

	# 2. 执行全表结构校验（重复 ID / 必填字段 / INFRA 豁免一致性）
	var validation_result := validate_config(registry_dictionary)
	if not bool(validation_result.get("valid", false)):
		var validation_errors: Array = validation_result.get("errors", [])
		ErrorReporter.emit_error(DOMAIN_NAME, "CONFIG_VALIDATION_FAILED", SystemBaseMessages.format(SystemBaseMessages.MSG_CONTRACT_VALIDATION_FAILED, {"errors": "; ".join(validation_errors)}))
		return false

	# 3. 反序列化契约条目与反向孤儿记录，并构建 O(1) 多键索引
	var raw_entries: Variant = registry_dictionary.get("entries", [])
	if raw_entries is Array:
		for raw_entry in raw_entries:
			if raw_entry is Dictionary:
				var entry: Variant = EntryClass.from_dto(raw_entry as Dictionary)
				_entries.append(entry)

	var raw_orphans: Variant = registry_dictionary.get("reverse_orphans", [])
	if raw_orphans is Array:
		for raw_orphan in raw_orphans:
			if raw_orphan is Dictionary:
				var orphan_dictionary: Dictionary = raw_orphan as Dictionary
				_reverse_orphans.append(orphan_dictionary)

	_rebuild_indexes()
	return true

## 从 contracts.json 装载契约条目：主配置路径、JSON 解析、schema 版本校验、
## infra_domains 与 entries 装配；任一步失败 emit_error 并置 _loaded 防重复装载
func _load_from_config() -> void:
	_entries.clear()
	_infra_domains.clear()
	_reverse_orphans.clear()
	# 清空预建索引，避免 find_all 返回空而 find_by_*/get_contract 仍返回陈旧条目的状态分裂
	_by_id.clear()
	_by_domain.clear()
	_by_view.clear()
	_by_domain_view.clear()
	_by_endpoint.clear()

	var registry_dictionary: Dictionary = {}
	if not FileAccess.file_exists(CONTRACT_CONFIG_PATH_PRIMARY) and GameConfig.has_table(CONTRACT_TABLE_NAME):
		var bundle_table: Variant = GameConfig.get_table(CONTRACT_TABLE_NAME, {})
		if bundle_table is Dictionary:
			registry_dictionary = bundle_table as Dictionary
	if registry_dictionary.is_empty():
		var text := _read_config_file_text()
		if text.is_empty():
			_loaded = true
			return
		registry_dictionary = _parse_json_dict(text)
	if registry_dictionary.is_empty():
		_loaded = true
		return

	_unpack_registry_sections(registry_dictionary)
	_loaded = true


## 配置字典结构校验（B2 门禁阻断）：schema 版本/必填字段/重复 ID/INFRA 豁免一致性逐项检查，
## 返回 {valid, errors}；损坏配置由 _load_from_config 拒绝装载
static func validate_config(config_payload: Dictionary) -> Dictionary:
	# 1. 校验顶层 Schema 版本与提取基准清单
	var errors: Array[String] = []
	if int(config_payload.get("$schema_version", -1)) != SUPPORTED_SCHEMA_VERSION:
		errors.append("SCHEMA_VERSION_MISMATCH")

	var infra_list: Array = config_payload.get("infra_domains", []) if config_payload.get("infra_domains", []) is Array else []
	var raw_entries: Array = config_payload.get("entries", []) if config_payload.get("entries", []) is Array else []
	var seen_ids: Dictionary = {}
	# 2. 逐条检查字典类型、必填三元字段、ID 唯一性与 INFRA 豁免一致
	for raw_entry in raw_entries:
		if not raw_entry is Dictionary:
			errors.append("ENTRY_NOT_DICTIONARY")
			continue
		var contract_id := String(raw_entry.get("contract_id", ""))
		var domain_name := String(raw_entry.get("domain_name", ""))
		var view_name := String(raw_entry.get("view_name", ""))
		if contract_id.is_empty() or domain_name.is_empty() or view_name.is_empty():
			errors.append("MISSING_REQUIRED_FIELD:" + contract_id)
		if seen_ids.has(contract_id):
			errors.append("DUPLICATE_CONTRACT_ID:" + contract_id)
		seen_ids[contract_id] = true
		var is_infra_exempt := bool(raw_entry.get("infra_exempt", false))
		if is_infra_exempt and not infra_list.has(domain_name):
			errors.append("INFRA_EXEMPT_VIOLATION:" + contract_id)
		elif not is_infra_exempt and infra_list.has(domain_name):
			errors.append("INFRA_EXEMPT_INCONSISTENT:" + contract_id)

	return {"valid": errors.is_empty(), "errors": errors}


## 向多键索引桶追加契约条目（桶不存在时自动初始化数组）
static func _append_index_bucket(index_map: Dictionary, bucket_key: Variant, entry: Variant) -> void:
	if not index_map.has(bucket_key):
		index_map[bucket_key] = []
	(index_map[bucket_key] as Array).append(entry)


## 装载期重建多键索引（_by_id/_by_domain/_by_view/_by_domain_view/_by_endpoint）
func _rebuild_indexes() -> void:
	_by_id.clear()
	_by_domain.clear()
	_by_view.clear()
	_by_domain_view.clear()
	_by_endpoint.clear()
	for entry in _entries:
		_by_id[entry.contract_id] = entry
		_append_index_bucket(_by_domain, entry.domain_name, entry)
		_append_index_bucket(_by_view, entry.view_name, entry)
		var domain_view_key := "%s|%s" % [entry.domain_name, entry.view_name]
		_append_index_bucket(_by_domain_view, domain_view_key, entry)
		var endpoint_key := int(entry.endpoint_kind)
		_append_index_bucket(_by_endpoint, endpoint_key, entry)


## 强制重载配置（清装载标志后重新 ensure_loaded，供配置热更新与测试隔离）
static func reload_from_config() -> void:
	_loaded = false
	ensure_loaded()


## 当前装载的契约配置 schema 版本（SUPPORTED_SCHEMA_VERSION=1）
static func get_schema_version() -> int:
	ensure_loaded()
	return _schema_version


## 返回 INFRA 后台服务域清单（副本数组，防外部突变内部 _infra_domains）
static func get_infra_domains() -> Array[String]:
	ensure_loaded()
	var infra_domains_copy: Array[String] = []
	for domain_id in _infra_domains:
		infra_domains_copy.append(domain_id)
	return infra_domains_copy


## 返回配置登记的 reverse_orphan 清单（副本，防外部突变；I1 审计数据化）
static func get_reverse_orphans() -> Array[Dictionary]:
	ensure_loaded()
	var orphans_copy: Array[Dictionary] = []
	for orphan_entry in _reverse_orphans:
		orphans_copy.append(orphan_entry)
	return orphans_copy


## 全量契约条目（懒装载后返回全部 entries 副本数组）
static func find_all() -> Array:
	ensure_loaded()
	return _entries.duplicate()


## 按域筛选契约条目（domain_name 精确匹配，走预建索引 O(1)）
static func find_by_domain(domain: String) -> Array:
	ensure_loaded()
	return (_by_domain.get(domain, []) as Array).duplicate()


## 按视图筛选契约条目（view_name 精确匹配，走预建索引 O(1)）
static func find_by_view(view: String) -> Array:
	ensure_loaded()
	return (_by_view.get(view, []) as Array).duplicate()


## 按 域+视图 组合筛选契约条目（domain_name 与 view_name 双键精确匹配，走预建索引 O(1)）
static func find_by_domain_view(domain: String, view: String) -> Array:
	ensure_loaded()
	return (_by_domain_view.get("%s|%s" % [domain, view], []) as Array).duplicate()


## 按端点类型筛选契约条目（endpoint_kind 精确匹配，走预建索引 O(1)）
static func find_by_endpoint(kind: int) -> Array:
	ensure_loaded()
	return (_by_endpoint.get(kind, []) as Array).duplicate()


## 按 contract_id 精确检索单条契约（走预建索引 O(1)，未命中返回 null）
static func get_contract(contract_id: String) -> Resource:
	ensure_loaded()
	return _by_id.get(contract_id, null)


## contract_id 是否已登记（get_contract 非空判定）
static func has_contract(contract_id: String) -> bool:
	return get_contract(contract_id) != null


## 完整性审计：对 coverage_marker=MISSING 的未覆盖域返回缺失 DTO/事件/命令 三清单
## （由数据驱动推导目标域列表）
static func audit_completeness() -> Dictionary:
	ensure_loaded()
	var missing_dto: Array[String] = []
	var missing_event: Array[String] = []
	var missing_command: Array[String] = []
	for entry in _entries:
		if entry.coverage_marker == "MISSING":
			var domain_name: String = String(entry.domain_name)
			if not missing_dto.has(domain_name):
				missing_dto.append(domain_name)
			if not missing_event.has(domain_name):
				missing_event.append(domain_name)
			if not missing_command.has(domain_name):
				missing_command.append(domain_name)

	return {
		"missing_dto": missing_dto,
		"missing_event": missing_event,
		"missing_command": missing_command
	}


## 破坏性变更判定：目标版本升高且携带 breaking_change_note 即视为破坏性
## （任一入参为空则保守判定为非破坏性）
static func is_breaking_change(from_entry: Variant, to_entry: Variant) -> bool:
	if from_entry == null or to_entry == null:
		return false
	if to_entry.contract_version > from_entry.contract_version and not to_entry.breaking_change_note.is_empty():
		return true
	return false
