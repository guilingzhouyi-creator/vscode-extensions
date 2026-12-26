# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/account/save_slot_dto.gd
# 架构定位: Value Object DTO / Data Transport Model
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: world_navigation | 配置:
# config/domains/account.json | 信号: EventBus 领域广播
# 职责说明: 毫秒级轻量存档封面元数据契约，支持死斗模式与生平传记查看。 默认值由 config/domains/account.json 的 save_slot/defaults 驱动。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## SaveSlotDTO：Value Object DTO / Data Transport Model
class_name SaveSlotDTO extends PoolableDtoBase

# ==============================================================================
# 一、插槽封面元数据（默认值均来自 save_slot/defaults 配置）
# ==============================================================================

var slot_id: String = GameConfig.get_string("domains.account", "save_slot/defaults/slot_id", "SLOT_01")
var character_name: String = GameConfig.get_string("domains.account", "save_slot/defaults/character_name", "Nameless Wanderer")
var title_prefix: String = GameConfig.get_string("domains.account", "save_slot/defaults/title_prefix", "Apprentice Adventurer")
var profession_tier_name: String = GameConfig.get_string("domains.account", "save_slot/defaults/profession_tier_name", "Novice Walker Tier 1")
var apparent_age: int = GameConfig.get_int("domains.account", "save_slot/defaults/apparent_age", 20)
var current_location_name: String = GameConfig.get_string("domains.account", "save_slot/defaults/current_location_name", "Unknown Region")
var play_time_seconds: int = GameConfig.get_int("domains.account", "save_slot/defaults/play_time_seconds", 0)
var is_permadeath_mode: bool = GameConfig.get_bool("domains.account", "save_slot/defaults/is_permadeath_mode", false)
var is_fallen: bool = GameConfig.get_bool("domains.account", "save_slot/defaults/is_fallen", false)
var last_saved_time_utc: int = GameConfig.get_int("domains.account", "save_slot/defaults/last_saved_time_utc", 0)
var save_file_sha256: String = GameConfig.get_string("domains.account", "save_slot/defaults/save_file_sha256", "")
var prologue_completed: bool = GameConfig.get_bool("domains.account", "save_slot/defaults/prologue_completed", false)
var prologue_checkpoint: Dictionary = {}
var world_slot_status: String = GameConfig.get_string("domains.account", "save_slot/defaults/world_slot_status", "OCCUPIED")
var world_id: String = GameConfig.get_string("domains.account", "save_slot/defaults/world_id", "WORLD_DEFAULT_SP_01")

# 角色本体档案（角色生命周期隔离域：与账号/世界数据严格分离，死亡按白名单精确清理）
var character_profile: CharacterProfile = null

## 角色本体数据归属判定（白名单，禁删全档）
func has_character_payload(key: String) -> bool:
	return character_profile != null and character_profile.has_payload(key)

## 精确清理角色本体子集（死亡处理唯一路径）
func clear_character_payload(key: String) -> void:
	if character_profile != null:
		character_profile.clear_payload(key)

## 挂载角色本体档案（创建角色第一步落盘）
func attach_character_profile(profile: CharacterProfile) -> void:
	character_profile = profile

# ==============================================================================
# 二、序列化与反序列化
# ==============================================================================

## 序列化为字典（含角色本体档案序列化；空档案落空字典）
func serialize() -> Dictionary:
	return {
		"slot_id": slot_id,
		"character_name": character_name,
		"title_prefix": title_prefix,
		"profession_tier_name": profession_tier_name,
		"apparent_age": apparent_age,
		"current_location_name": current_location_name,
		"play_time_seconds": play_time_seconds,
		"is_permadeath_mode": is_permadeath_mode,
		"is_fallen": is_fallen,
		"last_saved_time_utc": last_saved_time_utc,
		"save_file_sha256": save_file_sha256,
		"prologue_completed": prologue_completed,
		"prologue_checkpoint": prologue_checkpoint.duplicate(true),
		"world_slot_status": world_slot_status,
		"world_id": world_id,
		"character_profile": character_profile.serialize() if character_profile != null else {}
	}

## 反序列化：缺键一律沿用字段初值（即 save_slot/defaults 配置缺省），默认值单点化于此
static func deserialize(slot_payload: Dictionary) -> SaveSlotDTO:
	var slot_summary := SaveSlotDTO.new()
	slot_summary.slot_id = slot_payload.get("slot_id", slot_summary.slot_id)
	slot_summary.character_name = slot_payload.get("character_name", slot_summary.character_name)
	slot_summary.title_prefix = slot_payload.get("title_prefix", slot_summary.title_prefix)
	slot_summary.profession_tier_name = slot_payload.get("profession_tier_name", slot_summary.profession_tier_name)
	slot_summary.apparent_age = slot_payload.get("apparent_age", slot_summary.apparent_age)
	slot_summary.current_location_name = slot_payload.get("current_location_name", slot_summary.current_location_name)
	slot_summary.play_time_seconds = slot_payload.get("play_time_seconds", slot_summary.play_time_seconds)
	slot_summary.is_permadeath_mode = slot_payload.get("is_permadeath_mode", slot_summary.is_permadeath_mode)
	slot_summary.is_fallen = slot_payload.get("is_fallen", slot_summary.is_fallen)
	slot_summary.last_saved_time_utc = slot_payload.get("last_saved_time_utc", slot_summary.last_saved_time_utc)
	slot_summary.save_file_sha256 = slot_payload.get("save_file_sha256", slot_summary.save_file_sha256)
	slot_summary.prologue_completed = bool(slot_payload.get("prologue_completed", slot_summary.prologue_completed))
	var saved_checkpoint: Variant = slot_payload.get("prologue_checkpoint", {})
	if saved_checkpoint is Dictionary:
		slot_summary.prologue_checkpoint = saved_checkpoint.duplicate(true)
	slot_summary.world_slot_status = String(slot_payload.get("world_slot_status", slot_summary.world_slot_status))
	slot_summary.world_id = String(slot_payload.get("world_id", slot_summary.world_id))
	var raw_profile: Variant = slot_payload.get("character_profile", {})
	if raw_profile is Dictionary and not (raw_profile as Dictionary).is_empty():
		slot_summary.character_profile = CharacterProfile.deserialize(raw_profile as Dictionary)
	return slot_summary

## 对象池生命周期重置
func reset_state() -> void:
	super.reset_state()
	slot_id = GameConfig.get_string("domains.account", "save_slot/defaults/slot_id", "SLOT_01")
	character_name = GameConfig.get_string("domains.account", "save_slot/defaults/character_name", "Nameless Wanderer")
	title_prefix = GameConfig.get_string("domains.account", "save_slot/defaults/title_prefix", "Apprentice Adventurer")
	profession_tier_name = GameConfig.get_string("domains.account", "save_slot/defaults/profession_tier_name", "Novice Walker Tier 1")
	apparent_age = GameConfig.get_int("domains.account", "save_slot/defaults/apparent_age", 20)
	current_location_name = GameConfig.get_string("domains.account", "save_slot/defaults/current_location_name", "Unknown Region")
	play_time_seconds = GameConfig.get_int("domains.account", "save_slot/defaults/play_time_seconds", 0)
	is_permadeath_mode = GameConfig.get_bool("domains.account", "save_slot/defaults/is_permadeath_mode", false)
	is_fallen = GameConfig.get_bool("domains.account", "save_slot/defaults/is_fallen", false)
	last_saved_time_utc = GameConfig.get_int("domains.account", "save_slot/defaults/last_saved_time_utc", 0)
	save_file_sha256 = GameConfig.get_string("domains.account", "save_slot/defaults/save_file_sha256", "")
	prologue_completed = GameConfig.get_bool("domains.account", "save_slot/defaults/prologue_completed", false)
	world_slot_status = GameConfig.get_string("domains.account", "save_slot/defaults/world_slot_status", "OCCUPIED")
	world_id = GameConfig.get_string("domains.account", "save_slot/defaults/world_id", "WORLD_DEFAULT_SP_01")
	character_profile = null
	prologue_checkpoint.clear()
