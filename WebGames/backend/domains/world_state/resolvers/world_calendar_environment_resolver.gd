# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/resolvers/world_calendar_environment_resolver.gd
# 架构定位: Environment Resolver / Numerical Calculator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: world_navigation | 配置:
# config/domains/world_state.json | 信号: EventBus 领域广播
# 职责说明: 世界历法与时辰相位解析器，基于旅行历经时辰严密推导天候时相与环境载荷。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## WorldCalendarEnvironmentResolver：Environment Resolver / Numerical Calculator
class_name WorldCalendarEnvironmentResolver
extends RefCounted

const PHASE_DAWN: String = "DAWN"
const PHASE_NOON: String = "NOON"
const PHASE_DUSK: String = "DUSK"
const PHASE_MIDNIGHT: String = "MIDNIGHT"
const DOMAIN_WORLD_STATE_CONFIG: String = "domains.world_state"
const DEFAULT_DAWN_HOUR: int = 5
const DEFAULT_NOON_HOUR: int = 11
const DEFAULT_DUSK_HOUR: int = 17
const DEFAULT_MIDNIGHT_HOUR: int = 21
const MAX_HOUR_OF_DAY: int = 23
const HOURS_PER_DAY: int = 24

static var _phase_config_version: int = -1
static var _dawn_hour: int = DEFAULT_DAWN_HOUR
static var _noon_hour: int = DEFAULT_NOON_HOUR
static var _dusk_hour: int = DEFAULT_DUSK_HOUR
static var _midnight_hour: int = DEFAULT_MIDNIGHT_HOUR

## 按配置重载版本号同步昼夜相位小时边界缓存
static func _ensure_calendar_phases_fresh() -> void:
	var current_version: int = GameConfig.config_reload_version()
	if _phase_config_version == current_version:
		return
	var phase_table := GameConfig.get_dict(DOMAIN_WORLD_STATE_CONFIG, "calendar_phases", {})
	_dawn_hour = clampi(int(phase_table.get("dawn_hour", DEFAULT_DAWN_HOUR)), 0, MAX_HOUR_OF_DAY)
	_noon_hour = clampi(int(phase_table.get("noon_hour", DEFAULT_NOON_HOUR)), 0, MAX_HOUR_OF_DAY)
	_dusk_hour = clampi(int(phase_table.get("dusk_hour", DEFAULT_DUSK_HOUR)), 0, MAX_HOUR_OF_DAY)
	_midnight_hour = clampi(int(phase_table.get("midnight_hour", DEFAULT_MIDNIGHT_HOUR)), 0, MAX_HOUR_OF_DAY)
	_phase_config_version = current_version

## 根据累积旅行时辰与配置驱动相位阈值解析当前日夜相位
static func resolve_day_phase(travel_hours: int) -> String:
	_ensure_calendar_phases_fresh()
	var normalized_hour: int = posmod(travel_hours, HOURS_PER_DAY)

	if normalized_hour >= _dawn_hour and normalized_hour < _noon_hour:
		return PHASE_DAWN

	if normalized_hour >= _noon_hour and normalized_hour < _dusk_hour:
		return PHASE_NOON

	if normalized_hour >= _dusk_hour and normalized_hour < _midnight_hour:
		return PHASE_DUSK

	return PHASE_MIDNIGHT

## 构建并填充标准历法与环境天候状态传输对象
static func resolve_environment(
	years: int,
	months: int,
	days: int,
	travel_hours: int,
	mana_tier: int = 1
) -> WorldCalendarEnvironmentDTO:
	var environment := WorldCalendarEnvironmentDTO.new()
	environment.calendar_years = maxi(0, years)
	environment.calendar_months = maxi(1, months)
	environment.calendar_days = maxi(1, days)
	environment.travel_hours = maxi(0, travel_hours)
	environment.day_phase_key = resolve_day_phase(travel_hours)
	environment.mana_density_tier = maxi(1, mana_tier)
	return environment
