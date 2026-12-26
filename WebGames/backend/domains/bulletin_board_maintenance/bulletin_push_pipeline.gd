# ==============================================================================
# 模块归属: 业务领域层 (Domains · 治理、权限与持久化集群 (Governance & Persistence))
# 文件路径: res://backend/domains/bulletin_board_maintenance/bulletin_push_pipeline.gd
# 架构定位: Business Pipeline / Transaction Safe Orchestrator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/bulletin_board_maintenance.json | 信号: EventBus 领域广播
# 职责说明: 响应 GM 指令动态修改维护模式或发布紧急停机公告卡片
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## BulletinPushPipeline：Business Pipeline / Transaction Safe Orchestrator
class_name BulletinPushPipeline
extends RefCounted

const DEFAULT_MAINTENANCE_DURATION_SECONDS: int = 3600

## 切换系统维护状态并向全局广播维护公告
static func set_maintenance(
	board: BulletinBoardAggregate,
	should_enable_maintenance: bool,
	duration_seconds: int = DEFAULT_MAINTENANCE_DURATION_SECONDS,
	current_utc: int = 0,
	custom_message: String = ""
) -> Dictionary:
	board.server_maintenance_mode = should_enable_maintenance
	board.maintenance_end_timestamp_utc = current_utc + duration_seconds if should_enable_maintenance else 0
	# 未显式指定时回退到配置文案，避免同一句公告在代码里多处重复
	board.maintenance_notice_msg = custom_message if custom_message != "" else _notice_message()

	return {
		"success": true,
		"maintenance_mode": board.server_maintenance_mode,
		"end_timestamp_utc": board.maintenance_end_timestamp_utc
	}

# ==============================================================================
# 配置读取
# ==============================================================================

## 读取默认停机维护公告文案（narratives bulletin_board_maintenance 域）
static func _notice_message() -> String:
	return GameConfig.get_string(
		GameConfigTables.NARRATIVES_BULLETIN_BOARD_MAINTENANCE,
		"maintenance_notice",
		GameConfig.resolve_i18n_text("narratives.bulletin_board_maintenance.maintenance_notice")
	)
