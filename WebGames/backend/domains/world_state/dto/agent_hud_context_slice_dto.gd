# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/dto/agent_hud_context_slice_dto.gd
# 架构定位: Value Object DTO / Data Transport Model
# 依赖与触发: 上游: AuthoritativeHudSnapshotDTO, AgentHudSliceSolver | 下游: AgentHudTelemetryPacketDTO |
# 配置: config/domains/world_state.json | 信号: EventBus 领域广播
# 职责说明: 面向 Agent 的主页 HUD 纯净状态观测切片，100% 剥离表现层渲染杂质，提供强类型标量与去表现化通知列表。
# 退出语义与设计依据: 主页HUD面向Agent结构化切片流与行动空间双通道适配引擎设计规范 (Inv-AGENT-SLICE-PURITY-3)
# ==============================================================================

## AgentHudContextSliceDTO：Value Object DTO / Data Transport Model
class_name AgentHudContextSliceDTO
extends PoolableDtoBase

const DEFAULT_STAT_POOL: float = 100.0
const DEFAULT_ACTION_POOL: float = 10.0
const DEFAULT_FULL_RATIO: float = 1.0

# 一、基础身份切片
var account_id: String = ""
var character_id: String = ""
var character_name: String = ""
var race_id: String = "HUMAN"
var level: int = 1

# 二、生理体能切片 (数值与归一化安全比率 0.0 ~ 1.0)
var hp_current: float = DEFAULT_STAT_POOL
var hp_max: float = DEFAULT_STAT_POOL
var hp_ratio: float = DEFAULT_FULL_RATIO

var mp_current: float = DEFAULT_STAT_POOL
var mp_max: float = DEFAULT_STAT_POOL
var mp_ratio: float = DEFAULT_FULL_RATIO

var ap_current: float = DEFAULT_ACTION_POOL
var ap_max: float = DEFAULT_ACTION_POOL
var ap_ratio: float = DEFAULT_FULL_RATIO

# 三、资产与潜能切片
var wallet_gold: int = 0
var wallet_mana_monocrystals: int = 0
var ledger_nonce: int = 0
var unallocated_potential_points: int = 0
var attribute_values: Dictionary = {}
var title_rank_key: String = ""

# 四、环境历法切片
var calendar_year: int = 1
var calendar_month: int = 1
var calendar_day: int = 1
var day_phase_key: String = "DAWN"
var season_key: String = "SPRING"
var weather_key: String = "CLEAR"

# 五、任务进度切片 (标量)
var active_quest_id: String = ""
var active_quest_target_count: int = 0
var active_quest_current_count: int = 0
var is_quest_completable: bool = false

# 六、系统与网络元数据
var game_mode: String = "SINGLE_PLAYER"
var is_multiplayer_ready: bool = false
var unread_mail_count: int = 0

# 七、UI 引导提示与活动模态通知切片 (去表现化纯文本与交互指令)
var ui_notices: Array[HudUiNoticeDTO] = []

## 重置内部数据状态，供对象池无堆分配复用
func reset_state() -> void:
	# 1. 重置身份与生理池基础字段
	super.reset_state()
	account_id = ""
	character_id = ""
	character_name = ""
	race_id = "HUMAN"
	level = 1

	hp_current = DEFAULT_STAT_POOL
	hp_max = DEFAULT_STAT_POOL
	hp_ratio = DEFAULT_FULL_RATIO
	mp_current = DEFAULT_STAT_POOL
	mp_max = DEFAULT_STAT_POOL
	mp_ratio = DEFAULT_FULL_RATIO
	ap_current = DEFAULT_ACTION_POOL
	ap_max = DEFAULT_ACTION_POOL
	ap_ratio = DEFAULT_FULL_RATIO

	# 2. 重置经济账本、属性、历法、任务与模式字段
	wallet_gold = 0
	wallet_mana_monocrystals = 0
	ledger_nonce = 0
	unallocated_potential_points = 0
	attribute_values.clear()
	title_rank_key = ""

	calendar_year = 1
	calendar_month = 1
	calendar_day = 1
	day_phase_key = "DAWN"
	season_key = "SPRING"
	weather_key = "CLEAR"

	active_quest_id = ""
	active_quest_target_count = 0
	active_quest_current_count = 0
	is_quest_completable = false

	game_mode = "SINGLE_PLAYER"
	is_multiplayer_ready = false
	unread_mail_count = 0

	ui_notices.clear()

## 序列化当前对象为通用字典传输结构
func to_dto() -> Dictionary:
	# 1. 序列化 UI 引导与模态通知列表
	var notice_entries: Array[Dictionary] = []
	for notice_entry in ui_notices:
		if notice_entry != null:
			notice_entries.append(notice_entry.to_dto())

	# 2. 导出扁平化 HUD 观测切片字典
	return {
		"account_id": account_id,
		"character_id": character_id,
		"character_name": character_name,
		"race_id": race_id,
		"level": level,
		"hp_current": hp_current,
		"hp_max": hp_max,
		"hp_ratio": hp_ratio,
		"mp_current": mp_current,
		"mp_max": mp_max,
		"mp_ratio": mp_ratio,
		"ap_current": ap_current,
		"ap_max": ap_max,
		"ap_ratio": ap_ratio,
		"wallet_gold": wallet_gold,
		"wallet_mana_monocrystals": wallet_mana_monocrystals,
		"ledger_nonce": ledger_nonce,
		"unallocated_potential_points": unallocated_potential_points,
		"attribute_values": attribute_values.duplicate(true),
		"title_rank_key": title_rank_key,
		"calendar_year": calendar_year,
		"calendar_month": calendar_month,
		"calendar_day": calendar_day,
		"day_phase_key": day_phase_key,
		"season_key": season_key,
		"weather_key": weather_key,
		"active_quest_id": active_quest_id,
		"active_quest_target_count": active_quest_target_count,
		"active_quest_current_count": active_quest_current_count,
		"is_quest_completable": is_quest_completable,
		"game_mode": game_mode,
		"is_multiplayer_ready": is_multiplayer_ready,
		"unread_mail_count": unread_mail_count,
		"ui_notices": notice_entries
	}

## 从输入字典反序列化还原传输对象
static func from_dto(serialized_payload: Dictionary) -> AgentHudContextSliceDTO:
	# 1. 还原身份与生理池归一化比例字段
	var slice := AgentHudContextSliceDTO.new()
	slice.account_id = str(serialized_payload.get("account_id", ""))
	slice.character_id = str(serialized_payload.get("character_id", ""))
	slice.character_name = str(serialized_payload.get("character_name", ""))
	slice.race_id = str(serialized_payload.get("race_id", "HUMAN"))
	slice.level = int(serialized_payload.get("level", 1))

	slice.hp_current = float(serialized_payload.get("hp_current", 100.0))
	slice.hp_max = float(serialized_payload.get("hp_max", 100.0))
	slice.hp_ratio = float(serialized_payload.get("hp_ratio", 1.0))
	slice.mp_current = float(serialized_payload.get("mp_current", 100.0))
	slice.mp_max = float(serialized_payload.get("mp_max", 100.0))
	slice.mp_ratio = float(serialized_payload.get("mp_ratio", 1.0))
	slice.ap_current = float(serialized_payload.get("ap_current", 10.0))
	slice.ap_max = float(serialized_payload.get("ap_max", 10.0))
	slice.ap_ratio = float(serialized_payload.get("ap_ratio", 1.0))

	# 2. 还原经济、属性、历法、任务与模态通知数组
	slice.wallet_gold = int(serialized_payload.get("wallet_gold", 0))
	slice.wallet_mana_monocrystals = int(serialized_payload.get("wallet_mana_monocrystals", 0))
	slice.ledger_nonce = int(serialized_payload.get("ledger_nonce", 0))
	slice.unallocated_potential_points = int(serialized_payload.get("unallocated_potential_points", 0))
	slice.attribute_values = serialized_payload.get("attribute_values", {}).duplicate(true)
	slice.title_rank_key = str(serialized_payload.get("title_rank_key", ""))

	slice.calendar_year = int(serialized_payload.get("calendar_year", 1))
	slice.calendar_month = int(serialized_payload.get("calendar_month", 1))
	slice.calendar_day = int(serialized_payload.get("calendar_day", 1))
	slice.day_phase_key = str(serialized_payload.get("day_phase_key", "DAWN"))
	slice.season_key = str(serialized_payload.get("season_key", "SPRING"))
	slice.weather_key = str(serialized_payload.get("weather_key", "CLEAR"))

	slice.active_quest_id = str(serialized_payload.get("active_quest_id", ""))
	slice.active_quest_target_count = int(serialized_payload.get("active_quest_target_count", 0))
	slice.active_quest_current_count = int(serialized_payload.get("active_quest_current_count", 0))
	slice.is_quest_completable = bool(serialized_payload.get("is_quest_completable", false))

	slice.game_mode = str(serialized_payload.get("game_mode", "SINGLE_PLAYER"))
	slice.is_multiplayer_ready = bool(serialized_payload.get("is_multiplayer_ready", false))
	slice.unread_mail_count = int(serialized_payload.get("unread_mail_count", 0))

	slice.ui_notices.clear()
	var raw_notices: Array = serialized_payload.get("ui_notices", [])
	for notice_entry in raw_notices:
		if notice_entry is Dictionary:
			slice.ui_notices.append(HudUiNoticeDTO.from_dto(notice_entry))

	return slice
