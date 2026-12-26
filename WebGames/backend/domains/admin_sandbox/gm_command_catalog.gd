# ==============================================================================
# 模块归属: 业务领域层 (Domains · 治理、权限与持久化集群 (Governance & Persistence))
# 文件路径: res://backend/domains/admin_sandbox/gm_command_catalog.gd
# 架构定位: Domain Registry / Specification Catalog
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: currency_economy | 配置:
# infrastructure.admin.json | 信号: EventBus 领域广播
# 职责说明: 将 GM 沙盒作弊能力注册为聊天斜杠命令（min_admin_level = LEVEL_GAME_MASTER）， 具名静态 handler 桥接
# SandboxCheatSolver；context 契约： { admin, inventory, wallet, sheet, clock, catalog(物品注册表，必填) }
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## GmCommandCatalog：Domain Registry / Specification Catalog
class_name GmCommandCatalog
extends RefCounted

const BUILTIN_COMMANDS: Array[String] = ["give", "gold", "god", "time"]

## 注册内置 GM 命令（启动装配时调用；具名静态 handler，防静态注册表悬垂 Callable）
static func register_default_commands() -> void:
	var required_admin_level: int = AdminPermissionAggregate.AdminLevel.LEVEL_GAME_MASTER
	CommandRegistryEngine.register_command(
		"give", _give_handler, required_admin_level,
		GameConfig.resolve_i18n_text("protocol.gm.give.desc"),
		GameConfig.resolve_i18n_text("protocol.gm.give.usage")
	)
	CommandRegistryEngine.register_command(
		"gold", _gold_handler, required_admin_level,
		GameConfig.resolve_i18n_text("protocol.gm.gold.desc"),
		GameConfig.resolve_i18n_text("protocol.gm.gold.usage")
	)
	CommandRegistryEngine.register_command(
		"god", _god_handler, required_admin_level,
		GameConfig.resolve_i18n_text("protocol.gm.god.desc"),
		GameConfig.resolve_i18n_text("protocol.gm.god.usage")
	)
	CommandRegistryEngine.register_command(
		"time", _time_handler, required_admin_level,
		GameConfig.resolve_i18n_text("protocol.gm.time.desc"),
		GameConfig.resolve_i18n_text("protocol.gm.time.usage")
	)

## 注销内置 GM 命令（测试隔离与热重载场景调用）
static func unregister_default_commands() -> void:
	for command_spec in BUILTIN_COMMANDS:
		CommandRegistryEngine.unregister_command(str(command_spec))

## 具名静态 handler（禁 lambda）：从 context 取 admin 与领域对象，桥接沙盒求解器。
## 参数规范（唯一合法形态）：/give <统一英文名> [数量]；不接受 "id" 前缀、中文名或数字 ID。
static func _give_handler(command_ast: Variant, context: Dictionary) -> Dictionary:
	var admin: AdminPermissionAggregate = context.get("admin", null)
	if admin == null:
		return {"success": false, "reason": "NO_ADMIN_CONTEXT"}
	return SandboxCheatSolver.execute_cheat_command(admin, "GIVE_ITEM", command_ast.raw_arguments, context)

## 具名静态 handler：发放测试金币（桥接 SandboxCheatSolver.GIVE_GOLD）
static func _gold_handler(command_ast: Variant, context: Dictionary) -> Dictionary:
	var admin: AdminPermissionAggregate = context.get("admin", null)
	if admin == null:
		return {"success": false, "reason": "NO_ADMIN_CONTEXT"}
	return SandboxCheatSolver.execute_cheat_command(admin, "GIVE_GOLD", command_ast.raw_arguments, context)

## 具名静态 handler：切换无敌模式（桥接 SandboxCheatSolver.GOD_MODE）
static func _god_handler(command_ast: Variant, context: Dictionary) -> Dictionary:
	var admin: AdminPermissionAggregate = context.get("admin", null)
	if admin == null:
		return {"success": false, "reason": "NO_ADMIN_CONTEXT"}
	return SandboxCheatSolver.execute_cheat_command(admin, "GOD_MODE", command_ast.raw_arguments, context)

## 具名静态 handler：推进世界时钟（桥接 SandboxCheatSolver.ADVANCE_TIME）
static func _time_handler(command_ast: Variant, context: Dictionary) -> Dictionary:
	var admin: AdminPermissionAggregate = context.get("admin", null)
	if admin == null:
		return {"success": false, "reason": "NO_ADMIN_CONTEXT"}
	return SandboxCheatSolver.execute_cheat_command(admin, "ADVANCE_TIME", command_ast.raw_arguments, context)
