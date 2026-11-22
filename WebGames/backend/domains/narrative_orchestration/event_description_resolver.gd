# ==============================================================================
# 模块归属: 业务领域层 (Domains · 剧情、任务与社交集群 (Narrative & Social))
# 文件路径: res://backend/domains/narrative_orchestration/event_description_resolver.gd
# 架构定位: Headless Discrete Solver / Numerical Calculator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/narrative_orchestration.json | 信号: EventBus 领域广播
# 职责说明: 根据实际事件/上下文/结果（result.outcome 分支）生成事件描述——**不承担 事件判定**（生成于事件执行之后，result 由事件层写入，只读消费）。
# 文本生成收敛至统一文案核心 CopywritingResolver（结果分支/条件段/ {param} 填充/未填充拦截/键登记一处实现）；本类保留 EVENT_DESC_MISSING
# 配置存在性检查（测试断言兼容）与零判定时序（result 只读合并）。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## EventDescriptionResolver：Headless Discrete Solver / Numerical Calculator
class_name EventDescriptionResolver
extends RefCounted

## 事件描述解析：事件 + 上下文 + 结果 → 统一文案核心（结果分支模板）
## 时序：事件层执行/判定完成后调用（result.outcome 由事件层写入，描述层零判定）
static func resolve(
	event_id: String,
	context: Dictionary = {},
	execution_result: Dictionary = {},
	locale_override: String = ""
) -> Dictionary:
	# 配置存在性检查（迁移至文案单一真源 copywriting.narrative；顶层键即 event_id）
	var entry: Dictionary = GameConfig.get_dict("copywriting.narrative", event_id, {})
	if entry.is_empty():
		return {"success": false, "code": "EVENT_DESC_MISSING", "event_id": event_id}

	# 参数注入：context + result 只读合并（outcome 为分支选择键，不入文本参数）
	var template_parameters := _build_params(context, execution_result)

	# 文本生成：统一文案核心——outcome 结果分支（缺省回退 base）+ 未填充
	# 拦截 + 描述键登记（跨域唯一）在共享核心一处实现。
	# 统一文案键三段式：<域 narrative>.<条目 事件ID>.<字段 desc>
	return CopywritingResolver.resolve(
		"narrative." + event_id + ".desc", template_parameters, str(execution_result.get("outcome", "base")), locale_override)

## 参数注入：context（事件上下文）+ result（事件执行结果）只读合并（outcome 除外）
static func _build_params(context: Dictionary, execution_result: Dictionary) -> Dictionary:
	var template_parameters: Dictionary = {}
	for key in context.keys():
		template_parameters[key] = context[key]
	for key in execution_result.keys():
		if str(key) != "outcome":
			template_parameters[key] = execution_result[key]
	return template_parameters
