# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/solvers/game_mode_feature_solver.gd
# 架构定位: Headless Discrete Solver / Numerical Calculator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: world_navigation | 配置:
# config/domains/world_state.json | 信号: EventBus 领域广播
# 职责说明: 游戏模式特性解析求解器，解析单机、联机与默认安全沙盒下的系统开关矩阵。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## GameModeFeatureSolver：Headless Discrete Solver / Numerical Calculator
class_name GameModeFeatureSolver
extends RefCounted

const MODE_UNSELECTED: int = 0
const MODE_SINGLE_PLAYER: int = 1
const MODE_MULTIPLAYER: int = 2
const DOMAIN_WORLD_STATE_CONFIG: String = "domains.world_state"

static var _feature_config_version: int = -1
static var _cached_single_player_profile: Dictionary = {}
static var _cached_multiplayer_profile: Dictionary = {}

## 按配置重载版本号懒刷新单机与联机模式特性开关矩阵缓存
static func _ensure_feature_profiles_fresh() -> void:
	var current_version: int = GameConfig.config_reload_version()
	if _feature_config_version == current_version and not _cached_single_player_profile.is_empty():
		return
	var single_profile := GameConfig.get_dict(DOMAIN_WORLD_STATE_CONFIG, "mode_features/single_player", {})
	if single_profile.is_empty():
		single_profile = GameConfig.get_dict(DOMAIN_WORLD_STATE_CONFIG, "mode_feature_profiles/single_player", {})
	var multi_profile := GameConfig.get_dict(DOMAIN_WORLD_STATE_CONFIG, "mode_features/multiplayer", {})
	if multi_profile.is_empty():
		multi_profile = GameConfig.get_dict(DOMAIN_WORLD_STATE_CONFIG, "mode_feature_profiles/multiplayer", {})
	_cached_single_player_profile = single_profile.duplicate()
	_cached_multiplayer_profile = multi_profile.duplicate()
	_feature_config_version = current_version

## 将模式配置字典映射到 ModeFeatureManifestDTO，缺键使用模式安全默认值
static func _apply_profile_to_manifest(manifest: ModeFeatureManifestDTO, profile_data: Dictionary, is_multiplayer_mode: bool) -> void:
	manifest.show_matchmaking = bool(profile_data.get("show_matchmaking", is_multiplayer_mode))
	manifest.show_online_chat = bool(profile_data.get("show_online_chat", is_multiplayer_mode))
	manifest.show_real_money_shop = bool(profile_data.get("show_real_money_shop", is_multiplayer_mode))
	manifest.show_cross_server_guild = bool(profile_data.get("show_cross_server_guild", is_multiplayer_mode))
	manifest.enable_offline_cdkey = bool(profile_data.get("enable_offline_cdkey", not is_multiplayer_mode))
	manifest.enable_offline_gacha = bool(profile_data.get("enable_offline_gacha", not is_multiplayer_mode))
	manifest.enable_local_story_mail = bool(profile_data.get("enable_local_story_mail", not is_multiplayer_mode))

## 根据游戏运行模式由配置驱动解析特性清单（单机/联机配置由 domains.world_state/mode_features 提供）
static func resolve_features(game_mode: int) -> ModeFeatureManifestDTO:
	var manifest := ModeFeatureManifestDTO.new()
	manifest.game_mode = game_mode
	_ensure_feature_profiles_fresh()

	if game_mode == MODE_SINGLE_PLAYER:
		_apply_profile_to_manifest(manifest, _cached_single_player_profile, false)
		return manifest

	if game_mode == MODE_MULTIPLAYER:
		_apply_profile_to_manifest(manifest, _cached_multiplayer_profile, true)
		return manifest

	# 默认安全沙盒：全特性安全关闭
	manifest.show_matchmaking = false
	manifest.show_online_chat = false
	manifest.show_real_money_shop = false
	manifest.show_cross_server_guild = false
	manifest.enable_offline_cdkey = false
	manifest.enable_offline_gacha = false
	manifest.enable_local_story_mail = false
	return manifest
