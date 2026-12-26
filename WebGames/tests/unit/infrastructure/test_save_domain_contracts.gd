# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_save_domain_contracts.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 验证数据域单一所有权、统一域契约接口、信封契约保持、 配置/运行时分离与三级版本模型（TC-SV-01 ~ TC-SV-05）。
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：数据域划分与统一域契约 (Save Domain Contracts)
# ==============================================================================

## TestSaveDomainContracts：验证数据域单一所有权、统一域契约接口、信封契约保持、 配置/运行时分离与三级版本模型（TC-SV-01 ~ TC-SV-
class_name TestSaveDomainContracts extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array = []
	results.append(test_domain_single_ownership())
	results.append(test_unified_contract_signatures())
	results.append(test_envelope_contract_integrity())
	results.append(test_config_runtime_separation())
	results.append(test_three_tier_version_model())

	var all_passed: bool = true
	for case_outcome in results:
		if not bool(case_outcome.get("passed", false)):
			all_passed = false
			break
	return {
		"domain": "存档数据域划分与统一数据契约",
		"all_passed": all_passed,
		"results": results
	}

## TC-SV-01: 数据域划分单一所有权校验（Inv-SV-1）
static func test_domain_single_ownership() -> Dictionary:
	var manifest: Array = GameConfig.get_array("infrastructure.domains", "domains", [])
	var save_domains: Array[String] = []
	var duplicates: Array[String] = []

	for entry in manifest:
		var save_config: Dictionary = entry.get("save", {})
		if bool(save_config.get("enabled", false)):
			var identifier_key := String(entry.get("id", ""))
			if save_domains.has(identifier_key):
				duplicates.append(identifier_key)
			else:
				save_domains.append(identifier_key)

	# 核心业务持久化域必须齐备（至少 10 个关键域已登记）
	var required_key_domains: Array[String] = [
		"inventory", "world_navigation", "lattice_skill_book", "persistence_protocol",
		"lifecycle_physiology", "quest_causality", "currency_economy", "account",
		"character_creation", "game_settings"
	]
	var missing: Array[String] = []
	for request_envelope in required_key_domains:
		if not save_domains.has(request_envelope):
			missing.append(request_envelope)

	var passed := duplicates.is_empty() and missing.is_empty() and save_domains.size() >= 10
	return {
		"test": "TC-SV-01: 数据域划分单一所有权与关键业务域覆盖",
		"passed": passed,
		"duplicates": duplicates,
		"missing": missing,
		"registered_count": save_domains.size()
	}

## TC-SV-02: 统一域契约签名与纯值类型约束（Inv-SV-2/5）
static func test_unified_contract_signatures() -> Dictionary:
	# 构造虚拟数据提供者与接收者
	SaveDataAccessLayer.reset_for_tests()
	var test_inv := WearableInventoryAggregate.new()
	test_inv.owner_account_id = "test_player_001"

	# 1. 验证 WearableInventoryAggregate 实现统一接口
	var has_serialize: bool = test_inv.has_method("serialize")
	var serialized: Dictionary = test_inv.serialize() if has_serialize else {}
	var has_deserialize: bool = test_inv.has_method("deserialize")

	# 2. 验证纯值类型字典（无 Node、无 Object 句柄残留）
	var is_value_type: bool = true
	for entry_key in serialized.keys():
		var parsed_value: Variant = serialized[entry_key]
		if parsed_value is Object and not (parsed_value is RefCounted):
			is_value_type = false
			break

	# 3. 注册到统一访问层并装配
	SaveDataAccessLayer.register_provider("inventory", test_inv)
	var contract: Variant = SaveDataAccessLayer.get_contract("inventory")
	var contract_passed: bool = contract != null and contract.is_provider_registered()

	var payload: Dictionary = SaveDataAccessLayer.build_save_payload(["inventory"])
	var payload_data: Dictionary = payload.get("data", {})
	var assembled_passed: bool = payload_data.has("inventory")

	var passed: bool = has_serialize and has_deserialize and is_value_type and contract_passed and assembled_passed
	return {
		"test": "TC-SV-02: 统一域契约规范化序列化接口与纯值类型断言",
		"passed": passed,
		"has_serialize": has_serialize,
		"has_deserialize": has_deserialize,
		"is_value_type": is_value_type,
		"assembled_ok": assembled_passed
	}

## TC-SV-03: 信封契约保持与原子写签名机制（Inv-SV-2）
static func test_envelope_contract_integrity() -> Dictionary:
	var slot := "test_envelope_slot"
	var payload := {
		"data": {
			"inventory": { "equipped_payloads": {}, "owner_account_id": "acc_001" },
			"account": { "account_id": "acc_001", "level": 10 }
		}
	}

	var save_outcome := SaveDataAccessLayer.save_game(slot, payload)
	if not bool(save_outcome.get("success", false)):
		return { "test": "TC-SV-03: 信封契约保持与原子读写验证", "passed": false, "reason": "save_failed" }

	var load_outcome := SaveDataAccessLayer.load_game(slot)
	var load_passed: bool = bool(load_outcome.get("success", false))
	var meta: Dictionary = load_outcome.get("meta", {})
	var data_json: String = String(meta.get("data_json", ""))
	var sha256: String = String(meta.get("signature_sha256", ""))

	# 验证 SHA-256 签名指向 data_json 字符串本身（单字段信封契约）
	var calculated_sha: String = data_json.sha256_text()
	var sign_matches: bool = (calculated_sha == sha256)

	var passed: bool = load_passed and sign_matches and not data_json.is_empty()
	return {
		"test": "TC-SV-03: 信封契约保持与 data_json 单字段签名哈希校验",
		"passed": passed,
		"sha256_match": sign_matches
	}

## TC-SV-04: 配置/运行时分离（Inv-SV-3）
static func test_config_runtime_separation() -> Dictionary:
	var entry_item := ItemEntity.new()
	entry_item.item_id = "test_sword_01"
	entry_item.item_uid = "item_uid_9999"
	entry_item.template_id = "IRON_SWORD"
	entry_item.custom_name = "青锋剑"

	var serialized := entry_item.serialize()
	# 验证：存档中只保存持有实例状态与判别式，绝不保存全量静态物品配置定义
	var has_uid := serialized.has("item_uid")
	var has_id := serialized.has("item_id")
	# 物品定义中的全局静态文案、通用数值模板等不应重复存储
	var serialized_json := JSON.stringify(serialized)
	var no_scene_leaks := not serialized_json.contains("res://")

	# 技能格栅 AST 序列化验证
	var ast := SkillSubgraphAST.new()
	ast.signature_hash = "sig_hash_abc"
	var ast_serialized := ast.serialize()
	var ast_has_sig := ast_serialized.has("signature_hash")

	var passed := has_uid and has_id and no_scene_leaks and ast_has_sig
	return {
		"test": "TC-SV-04: 配置定义与运行时持有数据严格分离断言",
		"passed": passed,
		"has_uid": has_uid,
		"no_scene_leaks": no_scene_leaks
	}

## TC-SV-05: 三级版本模型识别与配置自洽（Inv-SV-4）
static func test_three_tier_version_model() -> Dictionary:
	# 1. Save Version (信封格式版本，persistence.json format_version)
	var save_version: String = GameConfig.get_string("infrastructure.persistence", "format_version", "")
	# 2. Schema Version (布局版本，persistence.json schema_version)
	var schema_version: int = GameConfig.get_int("infrastructure.persistence", "schema_version", 0)
	# 3. Domain Version (各域独立版本)
	var inv_contract: Variant = SaveDataAccessLayer.get_contract("inventory")
	var next_domain_version: int = int(inv_contract.domain_version) if inv_contract != null else 0

	var passed: bool = not save_version.is_empty() and schema_version >= 1 and next_domain_version >= 1
	return {
		"test": "TC-SV-05: 三级版本模型（Domain/Schema/Save）结构与配置自洽断言",
		"passed": passed,
		"save_version": save_version,
		"schema_version": schema_version,
		"inventory_domain_version": next_domain_version
	}
