# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/item_namespace_registry/magic_tier_registry.gd
# 架构定位: Domain Registry / Specification Catalog
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/item_namespace_registry.json | 信号: EventBus 领域广播
# 职责说明: 加载 config/domains/magic_tiers.json 唯一事实源，启动校验多项硬性 不变量（阶位梯度 11 阶单调 / 能力分级区间自洽可重叠 / 资质阈值递增
# / 实力称号 13 级单调 / 魔术非魔法边界），为技能/装备/角色/敌人提供 统一魔法基线查询（双维度：阶位梯度 × 能力分级）
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## MagicTierRegistry：Domain Registry / Specification Catalog
class_name MagicTierRegistry
extends RefCounted

# ==============================================================================
# 一、配置表与索引状态
# ==============================================================================

const CONFIG_TABLE: String = "domains.magic_tiers"

var _ranks: Dictionary = {} # rank(int) -> {name_key, strength_weight, ...}（阶位梯度）
var _tiers: Dictionary = {} # tier(int) -> {name_key, reference_interval, weight, ...}（能力分级）
var _bands: Dictionary = {} # band(int) -> {name_key, interval, ...}（阶位档次）
var _aptitudes: Dictionary = {} # aptitude(int) -> {name_key, backfire_threshold, mana_gate, rarity}
var _forms: Dictionary = {} # form(int) -> {name_key, phase_loss_min, phase_loss_max}
var _profession_ranks: Dictionary = {} # rank(int) -> {name_key, magic_domain}
var _rank_tier_index: Dictionary = {} # rank(1~11) -> Array[int]（能力分级候选——装配期构建，O(1) 查询）
var _rank_band_index: Dictionary = {} # rank(1~11) -> int（阶位档次——装配期构建，O(1) 查询）
var _ready: bool = false

# ==============================================================================
# 二、配置加载与索引装配
# ==============================================================================

## 重载全量魔法基线配置（阶位/能力分级/档次/资质/形态/称号），校验不变量后装配索引并登记名称键
func reload_configuration() -> void:
	# 严格类型化取值器 + 安全回退（禁 Variant get_value）
	var ranks_config: Dictionary = GameConfig.get_dict(CONFIG_TABLE, "rank_gradient", {})
	var tiers_config: Dictionary = GameConfig.get_dict(CONFIG_TABLE, "ability_tiers", {})
	var bands_config: Dictionary = GameConfig.get_dict(CONFIG_TABLE, "rank_bands", {})
	var aptitudes_config: Dictionary = GameConfig.get_dict(CONFIG_TABLE, "mana_aptitudes", {})
	var forms_config: Dictionary = GameConfig.get_dict(CONFIG_TABLE, "magic_forms", {})
	var professions_config: Dictionary = GameConfig.get_dict(CONFIG_TABLE, "profession_ranks", {})
	_ranks.clear()
	for key in ranks_config:
		var entry: Dictionary = ranks_config[key]
		_ranks[int(entry.get("rank", 0))] = entry
	_tiers.clear()
	for key in tiers_config:
		var entry: Dictionary = tiers_config[key]
		_tiers[int(entry.get("tier", 0))] = entry
	_bands.clear()
	for key in bands_config:
		var entry: Dictionary = bands_config[key]
		_bands[int(entry.get("band", 0))] = entry
	_aptitudes.clear()
	for key in aptitudes_config:
		var entry: Dictionary = aptitudes_config[key]
		_aptitudes[int(entry.get("aptitude", 0))] = entry
	_forms.clear()
	for key in forms_config:
		var entry: Dictionary = forms_config[key]
		_forms[int(entry.get("form", 0))] = entry
	_profession_ranks.clear()
	for key in professions_config:
		var entry: Dictionary = professions_config[key]
		_profession_ranks[int(entry.get("rank", 0))] = entry
	_ready = _validate_invariants()
	if _ready:
		_build_rank_indexes()
		_register_name_keys()

## 收集指定阶位所属参考区间对应的有序能力分级候选列表
func _collect_tier_candidates_for_rank(rank: int) -> Array:
	var candidates: Array = []
	for tier in _tiers:
		var entry: Dictionary = _tiers[tier]
		var raw_interval: Variant = entry.get("reference_interval")
		if raw_interval is Array:
			var interval := raw_interval as Array
			if interval.size() >= 2 and rank >= int(interval[0]) and rank <= int(interval[1]):
				candidates.append(int(entry.get("tier", 0)))
	candidates.sort()
	return candidates

## 查找指定阶位所属的阶位档次编号（未命中返回 0）
func _find_band_for_rank(rank: int) -> int:
	for band_key in _bands:
		var band_entry: Dictionary = _bands[band_key]
		var raw_interval: Variant = band_entry.get("interval")
		if raw_interval is Array:
			var band_interval := raw_interval as Array
			if band_interval.size() >= 2 and rank >= int(band_interval[0]) and rank <= int(band_interval[1]):
				return int(band_entry.get("band", 0))
	return 0

## 装配期构建 rank 反查索引（能力分级候选 / 阶位档次）——
## 运行时解析器 O(1) 查询，不再每次读配置遍历
func _build_rank_indexes() -> void:
	_rank_tier_index.clear()
	_rank_band_index.clear()
	for rank in range(1, 12):
		_rank_tier_index[rank] = _collect_tier_candidates_for_rank(rank)
		_rank_band_index[rank] = _find_band_for_rank(rank)

## 注册表是否就绪（不变量全通过且名称键登记无跨域冲突）
func is_ready() -> bool:
	return _ready

## 不变量校验（全部失败即注册表不可用）：
## 1) 阶位梯度 rank 1~11 严格连续递增（禁跨级倒置/断裂）；
## 2) 能力分级 tier 1~5（四等+超位）独立存在，参考区间自洽（1~11 内且 lo<=hi，**允许重叠**）；
## 3) 资质四档反噬阈值严格递增（1/3/6/9 语义保持）；
## 4) 实力称号 13 级 rank 1~13 严格连续，且 magic_domain 单调（魔术师档仅限低端，不得穿插）。
func _validate_invariants() -> bool:
	if not _validate_dimension_counts():
		return false
	if not _validate_ranks_continuity():
		return false
	if not _validate_tiers_intervals():
		return false
	if not _validate_bands_coverage():
		return false
	if not _validate_aptitudes_monotonicity():
		return false
	if not _validate_profession_ranks():
		return false
	return _validate_forms_loss()

## 校验阶位/能力分级/实力称号/形态四个维度的条目数量固定契约
func _validate_dimension_counts() -> bool:
	return _ranks.size() == 11 and _tiers.size() == 5 and _profession_ranks.size() == 13 and _forms.size() == 4

## 校验 11 阶位梯度等级从 1 到 11 严格连续递增
func _validate_ranks_continuity() -> bool:
	var rank_levels: Array[int] = []
	for rank in _ranks:
		rank_levels.append(int(_ranks[rank].get("level", 0)))
	rank_levels.sort()
	for level_index in range(rank_levels.size()):
		if rank_levels[level_index] != level_index + 1:
			return false
	return true

## 校验能力分级参考区间均为 1..11 内的合法闭区间
func _validate_tiers_intervals() -> bool:
	for tier in _tiers:
		var entry: Dictionary = _tiers[tier]
		var raw_interval: Variant = entry.get("reference_interval")
		if not (raw_interval is Array):
			return false
		var interval := raw_interval as Array
		if interval.size() < 2:
			return false
		var interval_min: int = int(interval[0])
		var interval_max: int = int(interval[1])
		if interval_min < 1 or interval_max > 11 or interval_min > interval_max:
			return false
	return true

## 校验 4 个阶位档次区间连续覆盖 1..11 全阶位范围
func _validate_bands_coverage() -> bool:
	if _bands.size() != 4:
		return false
	var band_intervals: Array = []
	for band in _bands:
		var entry: Dictionary = _bands[band]
		var raw_interval: Variant = entry.get("interval")
		if not (raw_interval is Array):
			return false
		var interval := raw_interval as Array
		if interval.size() < 2:
			return false
		var band_min: int = int(interval[0])
		var band_max: int = int(interval[1])
		if band_min < 1 or band_max > 11 or band_min > band_max:
			return false
		band_intervals.append([band_min, band_max])
	band_intervals.sort()
	var cursor := 1
	for band_range in band_intervals:
		if int(band_range[0]) > cursor:
			return false
		cursor = max(cursor, int(band_range[1]) + 1)
	return cursor == 12

## 校验资质各档位反噬阈值严格递增
func _validate_aptitudes_monotonicity() -> bool:
	var thresholds: Array[int] = []
	for aptitude_key in _aptitudes:
		thresholds.append(int(_aptitudes[aptitude_key].get("backfire_threshold", 0)))
	thresholds.sort()
	for threshold_index in range(thresholds.size() - 1):
		if thresholds[threshold_index] >= thresholds[threshold_index + 1]:
			return false
	return true

## 校验 13 级实力称号连续存在且 magic_domain 单调非递减
func _validate_profession_ranks() -> bool:
	var has_seen_magic_domain := false
	for rank_index in range(1, 14):
		if not _profession_ranks.has(rank_index):
			return false
		var entry: Dictionary = _profession_ranks[rank_index]
		if entry.is_empty():
			return false
		var is_magic: bool = bool(entry.get("magic_domain", false))
		if is_magic:
			has_seen_magic_domain = true
		elif has_seen_magic_domain:
			return false
	return true

## 校验魔法形态相位损耗上下界有限且下界不高于上界
func _validate_forms_loss() -> bool:
	for form in _forms:
		var form_entry: Dictionary = _forms[form]
		var loss_min: float = float(form_entry.get("phase_loss_min", 0.0))
		var loss_max: float = float(form_entry.get("phase_loss_max", 0.0))
		if not is_finite(loss_min) or not is_finite(loss_max) or loss_min > loss_max:
			return false
	return true

# ==============================================================================
# 三、基线查询接口
# ==============================================================================

## 按阶位取基线（未登记返回空字典）
func get_rank_baseline(rank: int) -> Dictionary:
	return _ranks.get(rank, {})

## 按能力分级取基线（未登记返回空字典）
func get_tier_baseline(tier: int) -> Dictionary:
	return _tiers.get(tier, {})

## 按阶位档次取基线（未登记返回空字典）
func get_band_baseline(band: int) -> Dictionary:
	return _bands.get(band, {})

## rank 反查能力分级候选（装配期索引 O(1)——供解析器注入查询）
func query_tier_candidates(rank: int) -> Array:
	return _rank_tier_index.get(rank, [])

## rank 反查阶位档次（装配期索引 O(1)——供解析器注入查询；越界返回 0）
func query_band(rank: int) -> int:
	return int(_rank_band_index.get(rank, 0))

## 按资质档取基线（未登记返回空字典）
func get_aptitude_baseline(aptitude: int) -> Dictionary:
	return _aptitudes.get(aptitude, {})

## 按魔法形态取基线（未登记返回空字典）
func get_form_baseline(form: int) -> Dictionary:
	return _forms.get(form, {})

## 按实力称号 rank 取基线（未登记返回空字典）
func get_profession_rank_baseline(rank: int) -> Dictionary:
	return _profession_ranks.get(rank, {})

## 修炼门槛判定：是否具备魔法修炼必要体质（魔适者 mana_gate=true）
func is_mana_gate_passed(aptitude: int) -> bool:
	return bool(get_aptitude_baseline(aptitude).get("mana_gate", false))

# ==============================================================================
# 四、名称键登记与全量导出
# ==============================================================================

## 统一名称注册表接线：魔法 name_key 全量登记（域所有者 = magic）。
## 英文默认回退 = 键本体（英文即机器可读名）；跨域冲突 → 注册表拒绝就绪并告警。
func _register_name_keys() -> void:
	var shared := LocalizationRegistryCatalog.get_shared()
	var collisions: Array = []
	for entry in _ranks.values():
		_register_one(shared, entry, collisions)
	for entry in _tiers.values():
		_register_one(shared, entry, collisions)
	for entry in _bands.values():
		_register_one(shared, entry, collisions)
	for entry in _aptitudes.values():
		_register_one(shared, entry, collisions)
	for entry in _forms.values():
		_register_one(shared, entry, collisions)
	for entry in _profession_ranks.values():
		_register_one(shared, entry, collisions)
	if not collisions.is_empty():
		_ready = false
		ErrorReporter.emit_error("item_namespace_registry", "NAME_KEY_COLLISION", TemplateFormatter.format("MagicTierRegistry: cross-domain name key collisions: {collisions}", {"collisions": JSON.stringify(collisions)}))

## 单条目名称键登记（域所有者 magic，英文默认回退键本体；跨域冲突入列）
func _register_one(shared: LocalizationRegistryCatalog, entry: Dictionary, collisions: Array) -> void:
	var key: String = str(entry.get("name_key", ""))
	if key.is_empty():
		return
	# 英文基础词条优先取词典文件值（config/i18n/en_US.json），未登记时默认回退键本体
	var english_name: String = str(shared._locale_dictionaries.get("en_US", {}).get(key, key))
	var register_result := shared.register_name_key(key, "magic", english_name)
	if not register_result.success:
		collisions.append(register_result)

## 按配置节与整数字段从 domains.magic_tiers 查询单条基线条目（未命中返回空字典）
static func lookup_config_entry(section: String, id_field: String, target_id: int) -> Dictionary:
	var table: Dictionary = GameConfig.get_dict(CONFIG_TABLE, section, {})
	for key in table:
		var raw_entry: Variant = table[key]
		if raw_entry is Dictionary and int((raw_entry as Dictionary).get(id_field, 0)) == target_id:
			return raw_entry as Dictionary
	return {}

## 全量基线导出（供遥测/统计/审计只读引用）
func export_baselines() -> Dictionary:
	return {
		"ranks": _ranks.duplicate(true),
		"tiers": _tiers.duplicate(true),
		"bands": _bands.duplicate(true),
		"aptitudes": _aptitudes.duplicate(true),
		"forms": _forms.duplicate(true),
		"profession_ranks": _profession_ranks.duplicate(true),
		"ready": _ready,
	}
