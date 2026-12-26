# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/currency_economy/character_wallet_entity.gd
# 架构定位: Domain Logic Component
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/currency.json | 信号: EventBus 领域广播
# 职责说明: 铜/银/金/白金换算比率、物理负重约束与战略能源魔单晶本位。 换算比率与单币质量由 config/currency.json 驱动，全配置驱动。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## CharacterWalletEntity：Domain Logic Component
class_name CharacterWalletEntity extends RefCounted

const COIN_COPPER: String = "copper"
const COIN_SILVER: String = "silver"
const COIN_GOLD: String = "gold"
const COIN_PLATINUM: String = "platinum"
const COIN_MONOCRYSTAL: String = "monocrystal"
const COIN_MANA_MONOCRYSTALS: String = "mana_monocrystals"
const DEFAULT_RATE_COPPER: int = 1
const DEFAULT_RATE_SILVER: int = 100
const DEFAULT_RATE_GOLD: int = 10000
const DEFAULT_RATE_PLATINUM: int = 1000000
const DEFAULT_COIN_MASS_KG: float = 0.010
const DEFAULT_MAX_DEBT_COPPER: int = 1000000000

## 合法币种字段（apply_delta 的键域；新增币种时在此登记）
const CURRENCY_FIELDS: Array[String] = [COIN_COPPER, COIN_SILVER, COIN_GOLD, COIN_PLATINUM, COIN_MANA_MONOCRYSTALS]

var copper: int = 0
var silver: int = 0
var gold: int = 0
var platinum: int = 0
var mana_monocrystals: int = 0 # 战略能源高阶本位货币

## CurrencyConfigCache：货币汇率与质量配置缓存
class CurrencyConfigCache extends RefCounted:
	var rate_copper: int = CharacterWalletEntity.DEFAULT_RATE_COPPER
	var rate_silver: int = CharacterWalletEntity.DEFAULT_RATE_SILVER
	var rate_gold: int = CharacterWalletEntity.DEFAULT_RATE_GOLD
	var rate_platinum: int = CharacterWalletEntity.DEFAULT_RATE_PLATINUM
	var rates_map: Dictionary = {}
	var mass_copper: float = CharacterWalletEntity.DEFAULT_COIN_MASS_KG
	var mass_silver: float = CharacterWalletEntity.DEFAULT_COIN_MASS_KG
	var mass_gold: float = CharacterWalletEntity.DEFAULT_COIN_MASS_KG
	var mass_platinum: float = CharacterWalletEntity.DEFAULT_COIN_MASS_KG
	var mass_monocrystal: float = CharacterWalletEntity.DEFAULT_COIN_MASS_KG
	var masses_map: Dictionary = {}
	var max_debt_copper: int = CharacterWalletEntity.DEFAULT_MAX_DEBT_COPPER

static var _currency_cache: CurrencyConfigCache = null
static var _currency_config_version: int = -1

## 按配置重载版本号懒刷新货币汇率、单币质量与负债上限缓存
static func _ensure_currency_cache() -> CurrencyConfigCache:
	# 1. 版本号命中时直接复用静态缓存
	var config_version: int = GameConfig.config_reload_version()
	if _currency_cache != null and _currency_config_version == config_version:
		return _currency_cache
	# 2. 装载四阶币种折算比率与单币质量表
	var cache := CurrencyConfigCache.new()
	cache.rate_copper = maxi(0, GameConfig.get_int(GameConfigTables.DOMAINS_CURRENCY, "rates/copper", DEFAULT_RATE_COPPER))
	cache.rate_silver = maxi(0, GameConfig.get_int(GameConfigTables.DOMAINS_CURRENCY, "rates/silver", DEFAULT_RATE_COPPER))
	cache.rate_gold = maxi(0, GameConfig.get_int(GameConfigTables.DOMAINS_CURRENCY, "rates/gold", DEFAULT_RATE_COPPER))
	cache.rate_platinum = maxi(0, GameConfig.get_int(GameConfigTables.DOMAINS_CURRENCY, "rates/platinum", DEFAULT_RATE_COPPER))
	cache.rates_map = {
		COIN_COPPER: cache.rate_copper,
		COIN_SILVER: cache.rate_silver,
		COIN_GOLD: cache.rate_gold,
		COIN_PLATINUM: cache.rate_platinum
	}
	cache.mass_copper = GameConfig.get_float(GameConfigTables.DOMAINS_CURRENCY, "coin_mass_kg/copper", DEFAULT_COIN_MASS_KG)
	cache.mass_silver = GameConfig.get_float(GameConfigTables.DOMAINS_CURRENCY, "coin_mass_kg/silver", DEFAULT_COIN_MASS_KG)
	cache.mass_gold = GameConfig.get_float(GameConfigTables.DOMAINS_CURRENCY, "coin_mass_kg/gold", DEFAULT_COIN_MASS_KG)
	cache.mass_platinum = GameConfig.get_float(GameConfigTables.DOMAINS_CURRENCY, "coin_mass_kg/platinum", DEFAULT_COIN_MASS_KG)
	cache.mass_monocrystal = GameConfig.get_float(GameConfigTables.DOMAINS_CURRENCY, "coin_mass_kg/monocrystal", DEFAULT_COIN_MASS_KG)
	cache.masses_map = {
		COIN_COPPER: cache.mass_copper,
		COIN_SILVER: cache.mass_silver,
		COIN_GOLD: cache.mass_gold,
		COIN_PLATINUM: cache.mass_platinum,
		COIN_MONOCRYSTAL: cache.mass_monocrystal
	}
	# 3. 写入负债上限并提交缓存版本锚点
	cache.max_debt_copper = maxi(0, GameConfig.get_int(GameConfigTables.DOMAINS_CURRENCY, "debt/max_debt_copper", DEFAULT_MAX_DEBT_COPPER))
	_currency_cache = cache
	_currency_config_version = config_version
	return cache

## 计算当前持有各类货币折算的铜币基准总价值
func get_total_copper_value() -> int:
	var cache := _ensure_currency_cache()
	return (
		copper * cache.rate_copper +
		silver * cache.rate_silver +
		gold * cache.rate_gold +
		platinum * cache.rate_platinum
	)

## 计算当前持有货币所产生的物理负重总千克数
func calculate_total_currency_mass_kg() -> float:
	var cache := _ensure_currency_cache()
	return (
		float(copper) * cache.mass_copper +
		float(silver) * cache.mass_silver +
		float(gold) * cache.mass_gold +
		float(platinum) * cache.mass_platinum +
		float(mana_monocrystals) * cache.mass_monocrystal
	)

# ==============================================================================
# 负债与赤字状态（支持突破下界）
# ==============================================================================

## 是否处于负债/赤字状态（折合铜币总资产小于 0）
func is_in_debt() -> bool:
	return get_total_copper_value() < 0

## 获取净负债额（折合铜币数；非负数，无负债时返回 0）
func get_net_debt_copper() -> int:
	var total := get_total_copper_value()
	return abs(total) if total < 0 else 0

## 允许突破下界的强制记账扣款（违约/罚金/欠款直接借记铜币赤字）
func incur_debt(debt_copper: int) -> Dictionary:
	if debt_copper <= 0:
		return {"success": false, "error_code": "NEGATIVE_AMOUNT"}
	var max_debt := _ensure_currency_cache().max_debt_copper
	if get_net_debt_copper() + debt_copper > max_debt:
		return {"success": false, "error_code": "DEBT_LIMIT_EXCEEDED"}
	copper -= debt_copper
	return {"success": true, "debt_delta": debt_copper}

# ==============================================================================
# 账本操作（全域钱包变更统一入口）
# ==============================================================================

## 多币种增减统一入口：键 ∈ CURRENCY_FIELDS，值为整数增量（负数即扣减）。
## 普通奖励只允许非负增量；扣款/追缴必须明确声明 can_allow_signed = true。
## 纯账本操作：不发事件、不做余额校验——带领域前置判定的定向扣减由调用方
## 先行检定后调用；需要「总额折算 + 阶梯扣除」语义时使用 try_spend。
func apply_transaction(delta: Dictionary, can_allow_signed: bool = false) -> Dictionary:
	if delta == null:
		return {"success": false, "error_code": "INVALID_DELTA"}
	var key_error := _validate_transaction_keys(delta)
	if not key_error.is_empty():
		return key_error

	var calculation_result := _calculate_transaction_values(delta, can_allow_signed)
	if not bool(calculation_result.get("ok", false)):
		return Dictionary(calculation_result.get("error", {}))

	var next_values: Dictionary = calculation_result.get("values", {})
	if can_allow_signed and not _validate_debt_limit(next_values):
		return {"success": false, "error_code": "DEBT_LIMIT_EXCEEDED"}

	from_dictionary(next_values)
	return {"success": true, "delta": delta.duplicate(true)}

## 校验增量键名合法性（必须属于 CURRENCY_FIELDS）
func _validate_transaction_keys(delta: Dictionary) -> Dictionary:
	for key in delta.keys():
		if not CURRENCY_FIELDS.has(str(key)):
			return {"success": false, "error_code": "UNKNOWN_CURRENCY", "currency": str(key)}
	return {}

## 计算交易后余额并执行类型/符号/溢出校验
func _calculate_transaction_values(delta: Dictionary, can_allow_signed: bool) -> Dictionary:
	var next_values := to_dictionary()
	for field in CURRENCY_FIELDS:
		if not delta.has(field):
			continue
		var check := _apply_field_delta(int(next_values[field]), delta[field], can_allow_signed)
		if not bool(check.get("ok", false)):
			return {"ok": false, "error": {"success": false, "error_code": check.get("error_code", ""), "currency": field}}
		next_values[field] = int(check.get("result", 0))
	return {"ok": true, "values": next_values}

## 校验并计算单币种字段增量
func _apply_field_delta(current: int, raw_value: Variant, can_allow_signed: bool) -> Dictionary:
	if not (raw_value is int or raw_value is float):
		return {"ok": false, "error_code": "INVALID_AMOUNT"}
	var amount := int(raw_value)
	if not can_allow_signed and amount < 0:
		return {"ok": false, "error_code": "NEGATIVE_AMOUNT"}
	var candidate: int = current + amount
	if _is_overflow(amount, current, candidate):
		return {"ok": false, "error_code": "AMOUNT_OVERFLOW"}
	return {"ok": true, "result": candidate}

## 检测整数加减是否发生数值溢出
func _is_overflow(amount: int, current: int, candidate: int) -> bool:
	if amount > 0 and candidate < current:
		return true
	if amount < 0 and candidate > current:
		return true
	return false

## 校验负债上限是否超额
func _validate_debt_limit(values: Dictionary) -> bool:
	var currency_cache := _ensure_currency_cache()
	var copper_total := int(values.copper) * currency_cache.rate_copper + int(values.silver) * currency_cache.rate_silver + int(values.gold) * currency_cache.rate_gold + int(values.platinum) * currency_cache.rate_platinum
	return -copper_total <= currency_cache.max_debt_copper

## 转换当前对象为基础字典数据结构
func to_dictionary() -> Dictionary:
	return {"copper": copper, "silver": silver, "gold": gold, "platinum": platinum, "mana_monocrystals": mana_monocrystals}

## 从基础字典数据恢复对象状态
func from_dictionary(values: Dictionary) -> void:
	for field in CURRENCY_FIELDS:
		if values.has(field):
			set(field, int(values[field]))

## 按铜币总价的阶梯支出：足额才扣（铜→银→金→白金，高等级币拆零找零回铜币）。
## 返回 false 时钱包分文未动（含防御性中途不足分支，正常情况下由总额预检保证不触发）。
## 注意与「单/双币种定向扣减」的语义差异：本方法按折算总额扣，银不够金来凑；
## 想要保持「只看指定币种字段」的判定请继续使用显式字段操作。
func try_spend(cost_copper: int) -> bool:
	# 1. 校验正消费额与折算总额是否足额
	if cost_copper <= 0:
		return false
	var total_copper_value := get_total_copper_value()
	if total_copper_value < cost_copper:
		return false

	# 2. 优先扣除铜币，不足部分按银→金→白金阶梯拆零找零
	var remaining_to_deduct := cost_copper

	var deduct_copper: int = min(copper, remaining_to_deduct)
	copper -= deduct_copper
	remaining_to_deduct -= deduct_copper

	if remaining_to_deduct > 0:
		remaining_to_deduct = _deduct_ladder("silver", remaining_to_deduct)

	if remaining_to_deduct > 0:
		remaining_to_deduct = _deduct_ladder("gold", remaining_to_deduct)

	if remaining_to_deduct > 0:
		remaining_to_deduct = _deduct_ladder("platinum", remaining_to_deduct)

	if remaining_to_deduct > 0:
		return false
	return true

## 在单个金属层级上按汇率扣减；超额找零回铜币，返回剩余未清偿金额
func _deduct_ladder(metal: String, remaining_to_deduct: int) -> int:
	# 汇率来自配置且可热重载，为 0 时下面的除法会产出 inf/NaN 并污染钱包结算
	var rate: int = maxi(1, _rate(metal))
	var available: int = get(metal)
	var metal_needed: int = int(ceil(float(remaining_to_deduct) / float(rate)))
	var deduct_metal: int = min(available, metal_needed)
	set(metal, available - deduct_metal)
	var metal_value: int = deduct_metal * rate
	if metal_value > remaining_to_deduct:
		copper += (metal_value - remaining_to_deduct)
		return 0
	return remaining_to_deduct - metal_value

# ==============================================================================
# 配置读取
# ==============================================================================

## 查询指定金属币种的铜币折算比率（命中缓存或回退配置读取）
func _rate(metal: String) -> int:
	# 折算率非负下限（Inv-VD-2）：键缺失或配置 <= 0 时按 0 折算，防止负数错乘放大债务
	var cache := _ensure_currency_cache()
	if cache.rates_map.has(metal):
		return int(cache.rates_map[metal])
	return maxi(0, GameConfig.get_int("domains.currency", "rates/" + metal, 1))
