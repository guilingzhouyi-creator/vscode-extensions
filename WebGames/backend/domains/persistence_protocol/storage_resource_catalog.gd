# ==============================================================================
# 模块归属: 业务领域层 (Domains · 治理、权限与持久化集群 (Governance & Persistence))
# 文件路径: res://backend/domains/persistence_protocol/storage_resource_catalog.gd
# 架构定位: Unified Storage Resource Catalog & Index Orchestrator
# 依赖与触发: 上游: GameConfig, PrimaryStorageEngine, AuxiliaryWorkerPool | 下游: FileAccess, JSON
# 职责说明: 统一储存资源目录中心：管理全域配置表、美术网格、贴图、文案与预制体的逻辑键
#           到物理路径的映射索引，为双域存储提供 O(1) 复杂度资源检索与分级启动清单编排，
#           彻底消灭磁盘递归扫盘。
# 退出语义与设计依据: 双域储存架构资源索引与寻址规范
# ==============================================================================

## StorageResourceCatalog：Unified Storage Resource Catalog & Index Orchestrator
class_name StorageResourceCatalog extends RefCounted

const PATH_RESOURCE_CATALOG: String = "res://config/infrastructure/resource_catalog.json"
const PATH_DOMAINS_JSON: String = "res://config/infrastructure/domains.json"
const TABLE_RESOURCE_CATALOG: String = "infrastructure.resource_catalog"
const TABLE_DOMAINS: String = "infrastructure.domains"
const PREFIX_CONFIG_KEY: String = "config."
const PREFIX_CONFIG_DIR: String = "res://config/"
const CAT_CONFIG: String = "config"
const EXT_JSON: String = ".json"
const DEFAULT_MANIFEST_BATCH_ID: String = "manifest_boot"
const DEFAULT_ESTIMATED_BYTES: int = 4096

static var _instance: RefCounted = null

var _entries: Dictionary = {}                # resource_id -> ResourceIndexEntryDTO
var _table_to_entry: Dictionary = {}         # table_name -> ResourceIndexEntryDTO
var _entries_by_category: Dictionary = {}    # category -> Array[ResourceIndexEntryDTO]
var _entries_by_priority: Dictionary = {}    # priority -> Array[ResourceIndexEntryDTO]
var _critical_tables: Dictionary = {}        # table_name -> true
var _loaded: bool = false

## 获取单例全局静态唯一实例
static func get_instance() -> RefCounted:
	if _instance == null:
		_instance = StorageResourceCatalog.new()
	return _instance

func _init() -> void:
	_entries = {}
	_table_to_entry = {}
	_entries_by_category = {}
	_entries_by_priority = {}
	_critical_tables = {}
	_loaded = false
	ensure_catalog_loaded()

## 底层纯字典 JSON 静态读取（平铺控制流）
static func _read_json_dict(path: String) -> Dictionary:
	if not FileAccess.file_exists(path):
		return {}
	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		return {}
	var text := file.get_as_text()
	file.close()
	var json := JSON.new()
	if json.parse(text) != OK or not (json.get_data() is Dictionary):
		return {}
	return json.get_data()

## 确保存档资源索引已加载（开发期读盘，发行包 res://config/ 剔除后回退 config.kdat）
func ensure_catalog_loaded() -> void:
	if _loaded:
		return
	_loaded = true

	# 开发期读取磁盘 JSON；发行包缺失文件时回退至打包快照表
	var catalog_root := _read_json_dict(PATH_RESOURCE_CATALOG)
	var domains_root := _read_json_dict(PATH_DOMAINS_JSON)
	if catalog_root.is_empty() or domains_root.is_empty():
		var bundle_tables: Dictionary = GameConfigLoader.load_bundle_tables_snapshot()
		if catalog_root.is_empty() and bundle_tables.get(TABLE_RESOURCE_CATALOG, null) is Dictionary:
			catalog_root = (bundle_tables[TABLE_RESOURCE_CATALOG] as Dictionary).duplicate(true)
		if domains_root.is_empty() and bundle_tables.get(TABLE_DOMAINS, null) is Dictionary:
			domains_root = (bundle_tables[TABLE_DOMAINS] as Dictionary).duplicate(true)

	# 登记启动关键表、自定义资源条目及各领域推断配置表
	for table_name in catalog_root.get("critical_boot_tables", []):
		_critical_tables[String(table_name)] = true
	var empty_entry: Dictionary = {}
	for raw_custom_entry in catalog_root.get("custom_entries", []):
		var custom_payload: Dictionary = raw_custom_entry if raw_custom_entry is Dictionary else empty_entry
		var resource_entry := ResourceIndexEntryDTO.from_dict(custom_payload) as ResourceIndexEntryDTO
		register_entry(resource_entry)

	for entry in domains_root.get("domains", []):
		_register_domain_entry(entry)

## 遍历单领域条目登记配置与子表
func _register_domain_entry(entry: Variant) -> void:
	var entry_payload: Dictionary = entry if entry is Dictionary else {}
	var config_table: String = entry_payload.get("config", "")
	if not config_table.is_empty():
		_register_inferred_table(config_table, StorageContractInterfaces.LoadPriority.NORMAL)
	var narrative_table: String = entry_payload.get("narrative", "")
	if not narrative_table.is_empty():
		_register_inferred_table(narrative_table, StorageContractInterfaces.LoadPriority.LOW)
	for raw_nested_table in entry_payload.get("sub_tables", []):
		var nested_table_key := String(raw_nested_table)
		if not nested_table_key.is_empty():
			_register_inferred_table(nested_table_key, StorageContractInterfaces.LoadPriority.NORMAL)

## 推导并注册配置表条目
func _register_inferred_table(table_name: String, default_priority: int) -> void:
	var resource_id := PREFIX_CONFIG_KEY + table_name
	if _entries.has(resource_id):
		return
	var parts := table_name.split(".")
	var relative_path := PREFIX_CONFIG_DIR + "/".join(parts) + EXT_JSON
	if not FileAccess.file_exists(relative_path):
		var core_path := PREFIX_CONFIG_DIR + "/".join(parts) + "/core" + EXT_JSON
		if FileAccess.file_exists(core_path):
			relative_path = core_path
	var resolved_priority := default_priority
	if _critical_tables.has(table_name) or _critical_tables.has(table_name + ".core"):
		resolved_priority = StorageContractInterfaces.LoadPriority.CRITICAL
	var entry := ResourceIndexEntryDTO.new(resource_id, relative_path, CAT_CONFIG, resolved_priority)
	entry.estimated_bytes = DEFAULT_ESTIMATED_BYTES
	entry.metadata["table_name"] = table_name
	register_entry(entry)

## 注册单个资源索引条目
func register_entry(entry: ResourceIndexEntryDTO) -> void:
	if entry == null or entry.resource_id.is_empty():
		return
	_entries[entry.resource_id] = entry
	# 解析关联配置表名并建立主表名与 .core 别名双向映射
	var table_name: String = String(entry.metadata.get("table_name", ""))
	if table_name.is_empty() and entry.resource_id.begins_with(PREFIX_CONFIG_KEY):
		table_name = entry.resource_id.substr(PREFIX_CONFIG_KEY.length())
	if not table_name.is_empty():
		_table_to_entry[table_name] = entry
		if table_name.ends_with(".core"):
			var base_name := table_name.substr(0, table_name.length() - 5)
			if not _table_to_entry.has(base_name):
				_table_to_entry[base_name] = entry
		elif not _table_to_entry.has(table_name + ".core"):
			_table_to_entry[table_name + ".core"] = entry

	# 按资源类别与加载优先级归档索引列表
	if not _entries_by_category.has(entry.category):
		_entries_by_category[entry.category] = []
	_entries_by_category[entry.category].append(entry)

	if not _entries_by_priority.has(entry.priority):
		_entries_by_priority[entry.priority] = []
	_entries_by_priority[entry.priority].append(entry)

## 根据逻辑键获取资源条目
func resolve_entry(resource_id: String) -> RefCounted:
	ensure_catalog_loaded()
	return _entries.get(resource_id, null)

## 根据表名快速解析配置条目
func resolve_config_table_entry(table_name: String) -> ResourceIndexEntryDTO:
	ensure_catalog_loaded()
	if _table_to_entry.has(table_name):
		return _table_to_entry[table_name]
	var resource_id := PREFIX_CONFIG_KEY + table_name
	if _entries.has(resource_id):
		return _entries[resource_id]
	# 未知动态表实时推导安全回退
	_register_inferred_table(table_name, StorageContractInterfaces.LoadPriority.NORMAL)
	return _table_to_entry.get(table_name, null)

## 是否存在资源索引
func has_resource(resource_id: String) -> bool:
	return resolve_entry(resource_id) != null

## 获取指定分类所有条目
func get_entries_by_category(category: String) -> Array:
	ensure_catalog_loaded()
	return _entries_by_category.get(category, []).duplicate()

## 获取指定优先级所有条目
func get_entries_by_priority(priority: int) -> Array:
	ensure_catalog_loaded()
	return _entries_by_priority.get(priority, []).duplicate()

## 获取 L0 启动阶段必需的核心基础配置表清单
func get_critical_boot_entries() -> Array:
	ensure_catalog_loaded()
	var critical_entries: Array = []
	for entry in _entries.values():
		var typed_entry := entry as ResourceIndexEntryDTO
		if typed_entry != null and typed_entry.priority == StorageContractInterfaces.LoadPriority.CRITICAL:
			critical_entries.append(typed_entry)
	return critical_entries

## 依据世界状态构建异步批量装载请求清单
func build_manifest_for_state(_state: Variant) -> BatchLoadRequestDTO:
	ensure_catalog_loaded()
	var batch := BatchLoadRequestDTO.new(DEFAULT_MANIFEST_BATCH_ID)
	for entry in _entries.values():
		var typed_entry := entry as ResourceIndexEntryDTO
		if typed_entry != null and typed_entry.priority > StorageContractInterfaces.LoadPriority.CRITICAL:
			batch.add_entry(typed_entry)
	return batch

## 清空已加载的资源索引与分类查找表，释放单例以便测试重新初始化
static func reset_for_tests() -> void:
	if _instance != null:
		_instance._entries.clear()
		_instance._table_to_entry.clear()
		_instance._entries_by_category.clear()
		_instance._entries_by_priority.clear()
		_instance._critical_tables.clear()
		_instance._loaded = false
	_instance = null
