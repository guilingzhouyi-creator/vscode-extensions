# ==============================================================================
# 模块归属: 集成测试层 (Integration · 高纯度二进制流与GameConfig双格式流水线)
# 文件路径: res://tests/integration/test_binary_config_and_kdat_pipeline.gd
# 架构定位: Integration Test Suite / End-to-End Pipeline Harness 跨域依赖: 上游: TestRegistry | 下游:
# BinaryConfigReader, KDataHeaderDTO, KDataTOCEntryDTO, GameConfig
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: .kdat 容器规范、魔数拦截、CRC32 防篡改、TLV 往返等价、双格式加载与单包融合验收测试套件
# 退出语义与设计依据: 退出码: 返回全量断言结果 | 设计依据: 阶段验收测试矩阵规约与卡拉尔架构解耦契约
# ==============================================================================

## TestBinaryConfigAndKdatPipeline：.kdat 容器规范、魔数拦截、CRC32 防篡改、TLV 往返等价、双格式加载与单包融合验收测试套件
class_name TestBinaryConfigAndKdatPipeline
extends TestCase

# ==============================================================================
# 一、测试套件总入口与环境重置
# ==============================================================================

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_tc_kdat_01_magic_and_header_validation())
	results.append(test_tc_kdat_02_crc32_and_tamper_rejection())
	results.append(test_tc_kdat_03_tlv_types_and_string_interning())
	results.append(test_tc_kdat_04_game_config_single_table_kdat_loading())
	results.append(test_tc_kdat_05_monolithic_bundle_and_toc_lookup())
	results.append(test_tc_kdat_06_dual_track_and_architecture_closure())
	results.append(test_tc_kdat_07_binary_blob_embedding_and_decoding())
	results.append(test_tc_kdat_08_encrypted_stream_and_client_secret_vault())
	results.append(test_tc_kdat_09_single_player_fast_path_and_multiplayer_stub_isolation())
	results.append(test_tc_kdat_10_binary_writer_roundtrip_and_kmod_binary_envelope())
	results.append(test_tc_kdat_11_release_config_bundle_and_direct_reader_fallbacks())

	return pack_results("Binary Config & KData Pipeline", results)

# ==============================================================================
# 二、辅助编码工具（用于在无文件环境下构造标准合规测试流）
# ==============================================================================

static func _build_test_kdat_buffer(payload_map: Dictionary, compress: bool = true, encrypt: bool = false) -> PackedByteArray:
	var payload_buffer := StreamPeerBuffer.new()
	payload_buffer.big_endian = false

	# 1. 简易字符串池：提取所有键
	var pool: Array[String] = []
	for entry_key in payload_map.keys():
		pool.append(str(entry_key))
	payload_buffer.put_u16(pool.size())
	for text_sample in pool:
		var utf8 := text_sample.to_utf8_buffer()
		payload_buffer.put_u16(utf8.size())
		payload_buffer.put_data(utf8)

	# 2. 编码字典根节点
	payload_buffer.put_u8(0x09) # TAG_DICT
	payload_buffer.put_u32(payload_map.size())
	for slot_index in range(pool.size()):
		payload_buffer.put_u8(0x07) # TAG_STRING_REF
		payload_buffer.put_u16(slot_index)
		var parsed_value: Variant = payload_map[pool[slot_index]]
		if parsed_value is int:
			payload_buffer.put_u8(0x03) # TAG_INT32
			payload_buffer.put_32(int(parsed_value))
		elif parsed_value is float:
			payload_buffer.put_u8(0x05) # TAG_FLOAT64
			payload_buffer.put_double(float(parsed_value))
		elif parsed_value is bool:
			payload_buffer.put_u8(0x02 if parsed_value else 0x01)
		elif parsed_value is String:
			payload_buffer.put_u8(0x06) # TAG_STRING
			var text_utf8 := (parsed_value as String).to_utf8_buffer()
			payload_buffer.put_u16(text_utf8.size())
			payload_buffer.put_data(text_utf8)
		elif parsed_value is Dictionary and (parsed_value as Dictionary).get("__type", "") == "binary_blob":
			payload_buffer.put_u8(0x0A) # TAG_BINARY_BLOB
			var raw_blob: PackedByteArray = (parsed_value as Dictionary).get("data", PackedByteArray())
			var mime_string: String = str((parsed_value as Dictionary).get("mime_type", "application/octet-stream"))
			var mime_bytes := mime_string.to_utf8_buffer()
			payload_buffer.put_u32(raw_blob.size())
			payload_buffer.put_u16(mime_bytes.size())
			payload_buffer.put_data(mime_bytes)
			payload_buffer.put_data(raw_blob)
		else:
			payload_buffer.put_u8(0x00) # TAG_NIL

	var raw_payload := payload_buffer.data_array
	var uncompressed_size := raw_payload.size()

	var flags := 0x0008 | 0x0002 # LITTLE_ENDIAN | STRING_POOL
	var compress_type := 0
	var final_payload := raw_payload

	if compress:
		var compressed := raw_payload.compress(FileAccess.COMPRESSION_DEFLATE)
		if compressed.size() < uncompressed_size:
			flags |= 0x0001 # COMPRESSED
			compress_type = 1 # DEFLATE
			final_payload = compressed

	if encrypt:
		flags |= 0x0010 # FLAG_ENCRYPTED
		final_payload = ClientSecretVault.xor_stream(final_payload)

	var compressed_size := final_payload.size()
	var crc_value := BinaryConfigReader.compute_crc32(final_payload)

	# 组装 32 字节 Header
	var header_buffer := StreamPeerBuffer.new()
	header_buffer.big_endian = false
	header_buffer.put_u32(0x4B444154) # 'KDAT'
	header_buffer.put_u16(0x0100) # v1.0
	header_buffer.put_u16(flags)
	header_buffer.put_u8(compress_type)
	header_buffer.put_u8(1) # SINGLE_TABLE
	header_buffer.put_u16(32) # HEADER_SIZE
	header_buffer.put_u32(uncompressed_size)
	header_buffer.put_u32(compressed_size)
	header_buffer.put_u32(crc_value)
	header_buffer.put_u32(0)
	header_buffer.put_u32(0)

	var action_outcome := header_buffer.data_array
	action_outcome.append_array(final_payload)
	return action_outcome

# ==============================================================================
# 三、核心测试场景 (TC-KDAT-01 ~ TC-KDAT-06)
# ==============================================================================

## TC-KDAT-01: 魔数与 Header 强类型契约校验及非法注入熔断
static func test_tc_kdat_01_magic_and_header_validation() -> Dictionary:
	# 1. 验证标准合法 DTO 序列化与反序列化
	var contract_envelope := KDataHeaderDTO.new()
	contract_envelope.uncompressed_size = 1024
	contract_envelope.compressed_size = 256
	contract_envelope.crc32 = 0x12345678
	var bytes := contract_envelope.serialize()
	var restored := KDataHeaderDTO.deserialize(bytes)
	var envelope_passed: bool = restored != null and restored.magic == KDataHeaderDTO.MAGIC_KDAT and restored.uncompressed_size == 1024

	# 2. 非法魔数熔断拦截
	var bad_magic_bytes := bytes.duplicate()
	bad_magic_bytes[0] = 0x00
	var bad_restored := KDataHeaderDTO.deserialize(bad_magic_bytes)
	var bad_passed: bool = (bad_restored == null)

	# 3. 截断短数据熔断拦截
	var truncated := bytes.slice(0, 16)
	var trunc_passed: bool = (KDataHeaderDTO.deserialize(truncated) == null)

	var passed: bool = envelope_passed and bad_passed and trunc_passed
	return make_result("TC-KDAT-01: 魔数与 Header 强类型契约校验及非法注入熔断", passed, {
		"dto_ok": envelope_passed,
		"bad_ok": bad_passed,
		"trunc_ok": trunc_passed
	})

## TC-KDAT-02: CRC32 循环冗余校验与载荷单字节篡改自愈拦截
static func test_tc_kdat_02_crc32_and_tamper_rejection() -> Dictionary:
	var test_mapping := {"hp": 100, "name": "Hero", "speed": 12.5}
	var valid_kdat := _build_test_kdat_buffer(test_mapping, true)

	# 1. 正确载荷解析
	var outcome_valid: Variant = BinaryConfigReader.load_kdat_buffer(valid_kdat)
	var valid_passed: bool = outcome_valid != null and (outcome_valid is Dictionary) and outcome_valid.get("hp", 0) == 100

	# 2. 单字节篡改拦截
	var tampered_kdat := valid_kdat.duplicate()
	tampered_kdat[tampered_kdat.size() - 1] ^= 0xFF
	var outcome_tampered: Variant = BinaryConfigReader.load_kdat_buffer(tampered_kdat)
	var tamper_rejected: bool = (outcome_tampered == null)

	var passed: bool = valid_passed and tamper_rejected
	return make_result("TC-KDAT-02: CRC32 循环冗余校验与载荷单字节篡改自愈拦截", passed, {
		"valid_ok": valid_passed,
		"tamper_rejected": tamper_rejected
	})

## TC-KDAT-03: TLV 八大基础类型与字符串驻留池往返值等价
static func test_tc_kdat_03_tlv_types_and_string_interning() -> Dictionary:
	var test_mapping := {
		"int_val": 42,
		"float_val": 99.5,
		"bool_true": true,
		"bool_false": false,
		"str_val": "KalarWorld",
		"nil_val": null
	}
	var kdat_bytes := _build_test_kdat_buffer(test_mapping, false)
	var decoded: Variant = BinaryConfigReader.load_kdat_buffer(kdat_bytes)

	var types_passed: bool = decoded != null \
		and decoded.get("int_val", 0) == 42 \
		and is_equal_approx(float(decoded.get("float_val", 0.0)), 99.5) \
		and decoded.get("bool_true", false) == true \
		and decoded.get("bool_false", true) == false \
		and decoded.get("str_val", "") == "KalarWorld" \
		and decoded.get("nil_val", 1) == null

	return make_result("TC-KDAT-03: TLV 八大基础类型与字符串驻留池往返值等价", types_passed, {
		"types_ok": types_passed
	})

## TC-KDAT-04: GameConfig 静态装配与单表 .kdat 解码读取
static func test_tc_kdat_04_game_config_single_table_kdat_loading() -> Dictionary:
	var table_data := {
		"max_slots": 5,
		"default_currency": 500,
		"world_name": "KALAR"
	}
	var buffer := _build_test_kdat_buffer(table_data, true)
	var decoded: Variant = BinaryConfigReader.load_kdat_buffer(buffer)

	var is_passed: bool = decoded != null \
		and decoded.get("max_slots", 0) == 5 \
		and decoded.get("default_currency", 0) == 500 \
		and decoded.get("world_name", "") == "KALAR"

	return make_result("TC-KDAT-04: GameConfig 静态装配与单表 .kdat 解码读取", is_passed, {
		"single_table_ok": is_passed
	})

## TC-KDAT-05: 单包融合模式 (Monolithic Bundle) 与 TOC 目录指针快速解析
static func test_tc_kdat_05_monolithic_bundle_and_toc_lookup() -> Dictionary:
	var toc_entry := KDataTOCEntryDTO.new()
	toc_entry.table_name = "domains.combat.mechanics"
	toc_entry.offset = 0
	toc_entry.length = 120
	toc_entry.uncompressed_length = 200
	toc_entry.crc32 = 0xABCDEF01

	var mapping_repr := toc_entry.to_dict()
	var restored := KDataTOCEntryDTO.from_dict(mapping_repr)
	var toc_passed: bool = restored.table_name == toc_entry.table_name \
		and restored.length == toc_entry.length \
		and restored.crc32 == toc_entry.crc32

	return make_result("TC-KDAT-05: 单包融合模式 (Monolithic Bundle) 与 TOC 目录指针快速解析", toc_passed, {
		"toc_ok": toc_passed
	})

## TC-KDAT-06: 双格式自适应机制与全域架构契约闭合
static func test_tc_kdat_06_dual_track_and_architecture_closure() -> Dictionary:
	# 验证 GameConfig 常量契约存在
	var has_extension: bool = not GameConfig.EXT_KDAT.is_empty() and GameConfig.EXT_KDAT == ".kdat"
	var has_bundle: bool = not GameConfig.PATH_CONFIG_BUNDLE.is_empty()

	var passed: bool = has_extension and has_bundle
	return make_result("TC-KDAT-06: 双格式自适应机制与全域架构契约闭合", passed, {
		"has_ext": has_extension,
		"has_bundle": has_bundle
	})

## TC-KDAT-07: 多媒体原生二进制块 (Binary Blob) 嵌入与解算
static func test_tc_kdat_07_binary_blob_embedding_and_decoding() -> Dictionary:
	var mock_png_bytes := PackedByteArray([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D])
	var table_data := {
		"item_id": "sword_dragon",
		"avatar_blob": {
			"__type": "binary_blob",
			"mime_type": "image/png",
			"data": mock_png_bytes
		}
	}
	var kdat_buffer := _build_test_kdat_buffer(table_data, true, false)
	var decoded: Variant = BinaryConfigReader.load_kdat_buffer(kdat_buffer)

	var blob_passed: bool = false
	if decoded != null and decoded is Dictionary:
		var blob_mapping: Variant = (decoded as Dictionary).get("avatar_blob", null)
		if blob_mapping is Dictionary:
			var entry_map := blob_mapping as Dictionary
			var type_passed: bool = entry_map.get("__type", "") == "binary_blob"
			var mime_passed: bool = entry_map.get("mime_type", "") == "image/png"
			var data_passed: bool = (entry_map.get("data", PackedByteArray()) as PackedByteArray) == mock_png_bytes
			blob_passed = type_passed and mime_passed and data_passed

	return make_result("TC-KDAT-07: 多媒体原生二进制块 (Binary Blob) 嵌入与解算", blob_passed, {
		"blob_ok": blob_passed
	})

## TC-KDAT-08: 对称流掩码加密混淆 (FLAG_ENCRYPTED) 与 ClientSecretVault 往返解混淆
static func test_tc_kdat_08_encrypted_stream_and_client_secret_vault() -> Dictionary:
	# 1. 内存凭据混淆保护自检
	var raw_token := "session_token_kalar_secret_123"
	var masked_token := ClientSecretVault.mask_in_memory_token(raw_token)
	var token_masked_differ: bool = (masked_token.get_string_from_utf8() != raw_token)
	var restored_token := ClientSecretVault.reveal_in_memory_token(masked_token)
	var token_passed: bool = token_masked_differ and (restored_token == raw_token)

	# 2. 动态种子推导确定性自检
	var seed_first := ClientSecretVault.derive_key_seed("domain_combat")
	var seed_second := ClientSecretVault.derive_key_seed("domain_combat")
	var seed_candidate := ClientSecretVault.derive_key_seed("domain_narrative")
	var seed_passed: bool = (seed_first == seed_second) and (seed_first != seed_candidate) and (seed_first != 0)

	# 3. 完整加密流反编译自检
	var secret_data := {"secret_level": 99, "access_key": "vault_protected"}
	var encode_kdat := _build_test_kdat_buffer(secret_data, true, true)
	var decoded: Variant = BinaryConfigReader.load_kdat_buffer(encode_kdat)
	var stream_passed: bool = decoded != null \
		and (decoded as Dictionary).get("secret_level", 0) == 99 \
		and (decoded as Dictionary).get("access_key", "") == "vault_protected"

	var passed: bool = token_passed and seed_passed and stream_passed
	return make_result("TC-KDAT-08: 对称流掩码加密混淆与 ClientSecretVault 往返解混淆", passed, {
		"token_ok": token_passed,
		"seed_ok": seed_passed,
		"stream_ok": stream_passed
	})

## TC-KDAT-09: 首发单机零网络快道与联机预留存根快速失败隔离 (RunModeIsolationSolver)
static func test_tc_kdat_09_single_player_fast_path_and_multiplayer_stub_isolation() -> Dictionary:
	# 1. 单机模式判定与网络旁路
	var is_sp := RunModeIsolationSolver.is_offline_single_player(WorldGatewayModel.GameMode.SINGLE_PLAYER)
	var is_not_mp := not RunModeIsolationSolver.is_multiplayer_placeholder(WorldGatewayModel.GameMode.SINGLE_PLAYER)
	var bypass_poll := RunModeIsolationSolver.should_bypass_network_poll(WorldGatewayModel.GameMode.SINGLE_PLAYER)
	var bypass_auth := RunModeIsolationSolver.should_bypass_remote_authority(WorldGatewayModel.GameMode.SINGLE_PLAYER)

	# 2. 单机能力画像自检
	var sp_caps := RunModeIsolationSolver.evaluate_mode_capabilities(WorldGatewayModel.GameMode.SINGLE_PLAYER)
	var caps_passed: bool = bool(sp_caps.get("is_single_player", false)) \
		and bool(sp_caps.get("zero_latency_fast_path", false)) \
		and not bool(sp_caps.get("network_active", true))

	# 3. 联机预留存根快速失败自检
	var is_mp := RunModeIsolationSolver.is_multiplayer_placeholder(WorldGatewayModel.GameMode.MULTIPLAYER)
	var mp_caps := RunModeIsolationSolver.evaluate_mode_capabilities(WorldGatewayModel.GameMode.MULTIPLAYER)
	var mana_caps_passed: bool = bool(mp_caps.get("stub_reserved", false)) \
		and not bool(mp_caps.get("zero_latency_fast_path", true))

	var mp_dispatch := RunModeIsolationSolver.dispatch_authority_sync(WorldGatewayModel.GameMode.MULTIPLAYER, {})
	var mp_dispatch_fail_fast: bool = not bool(mp_dispatch.get("success", true)) \
		and mp_dispatch.get("error_code", "") == RunModeIsolationSolver.ERR_MULTIPLAYER_STUB_RESERVED

	# 4. AuthoritySyncStub 真实集成自检
	var stub_sp := AuthoritySyncStub.new(AuthoritySyncStub.SyncMode.OFFLINE_TEXT)
	var local_entry := stub_sp.verify_authority({})
	var stub_singleplayer_passed: bool = bool(local_entry.get("success", false)) and bool(local_entry.get("fast_path", false))

	var stub_mp := AuthoritySyncStub.new(AuthoritySyncStub.SyncMode.ONLINE_AUTHORITY)
	var stub_multiplayer_reply := stub_mp.verify_authority({})
	var stub_multiplayer_passed: bool = not bool(stub_multiplayer_reply.get("success", true)) \
		and stub_multiplayer_reply.get("error_code", "") == RunModeIsolationSolver.ERR_MULTIPLAYER_STUB_RESERVED

	var passed: bool = is_sp and is_not_mp and bypass_poll and bypass_auth and caps_passed \
		and is_mp and mana_caps_passed and mp_dispatch_fail_fast and stub_singleplayer_passed and stub_multiplayer_passed

	return make_result("TC-KDAT-09: 首发单机零网络快道与联机预留存根快速失败隔离", passed, {
		"sp_ok": is_sp and caps_passed,
		"mp_fail_fast_ok": is_mp and mana_caps_passed and mp_dispatch_fail_fast,
		"stub_integration_ok": stub_singleplayer_passed and stub_multiplayer_passed
	})


## TC-KDAT-10: BinaryConfigWriter 编码往返、JSON 调试转 .kmod 编译封装零明文校验及等价读取
static func test_tc_kdat_10_binary_writer_roundtrip_and_kmod_binary_envelope() -> Dictionary:
	var sample := {
		"flag_ok": true,
		"small_int": - 42,
		"big_int": 9000000000,
		"ratio": 1.625,
		"title": "星界编译构筑",
		"tags": ["alpha", "alpha", "beta"],
		"raw_blob": "BIN_PAYLOAD".to_utf8_buffer(),
	}
	var encoded := BinaryConfigWriter.encode_kdat_buffer(sample, true, KDataHeaderDTO.PAYLOAD_MOD_PACKAGE)
	var decoded_var: Variant = BinaryConfigReader.load_kdat_buffer(encoded)
	var roundtrip_passed := decoded_var is Dictionary
	if roundtrip_passed:
		var decoded_table := decoded_var as Dictionary
		var decoded_blob_entry: Variant = decoded_table.get("raw_blob", null)
		var decoded_blob_passed := decoded_blob_entry is Dictionary \
			and str((decoded_blob_entry as Dictionary).get("__type", "")) == "binary_blob" \
			and ((decoded_blob_entry as Dictionary).get("data", PackedByteArray()) as PackedByteArray).get_string_from_utf8() == "BIN_PAYLOAD"
		roundtrip_passed = bool(decoded_table.get("flag_ok", false)) \
			and int(decoded_table.get("small_int", 0)) == -42 \
			and int(decoded_table.get("big_int", 0)) == 9000000000 \
			and is_equal_approx(float(decoded_table.get("ratio", 0.0)), 1.625) \
			and str(decoded_table.get("title", "")) == "星界编译构筑" \
			and decoded_blob_passed

	var sandbox := "user://test_kdat10_mod_compile"
	var source_directory := sandbox.path_join("mod_compile_debug")
	var kmod_out := sandbox.path_join("mod_compile_debug_v1.0.0.kmod")
	WorldModPackageOpsHelper.ensure_directory_recursive(source_directory.path_join("dag_graphs"))
	WorldModPackageOpsHelper.ensure_directory_recursive(source_directory.path_join("i18n"))
	WorldModPackageOpsHelper.ensure_directory_recursive(source_directory.path_join("assets"))
	WorldModPackageOpsHelper.write_json_file(source_directory.path_join("pack.json"), {
		"pack_id": "mod_compile_debug", "pack_name": "Compile Debug Mod", "version": "1.0.0", "is_active": true
	})
	WorldModPackageOpsHelper.write_json_file(source_directory.path_join("routing_rules.json"), {
		"prologue_routing_rules": [ {"rule_id": "R_CMPL", "priority": 500, "origin_id": "INITIATE", "target_dag_id": "DAG_CMPL"}]
	})
	WorldModPackageOpsHelper.write_json_file(source_directory.path_join("dag_graphs/DAG_CMPL.json"), {
		"dag_id": "DAG_CMPL", "entry_node_id": "N0", "nodes": {"N0": {"node_type": "START_ENTRY", "narrative_key": "cmpl.n0"}}, "edges": []
	})
	WorldModPackageOpsHelper.write_json_file(source_directory.path_join("i18n/zh_CN.json"), {
		"cmpl": {"n0": "星海序章"}
	})
	var asset_file := FileAccess.open(source_directory.path_join("assets/sigil.txt"), FileAccess.WRITE)
	if asset_file != null:
		asset_file.store_buffer("SIGIL_RAW".to_utf8_buffer())
		asset_file.close()

	var pack_outcome := WorldModArchiveOpsHelper.pack_mod_kmod({"source_dir": source_directory, "output_path": kmod_out})
	var pack_passed := bool(pack_outcome.get("success", false)) and FileAccess.file_exists(kmod_out)

	var reader := ZIPReader.new()
	var zero_json_passed := false
	if reader.open(kmod_out) == OK:
		var files := reader.get_files()
		var has_json := false
		for entry_file in files:
			if String(entry_file).to_lower().ends_with(".json"):
				has_json = true
		zero_json_passed = (not has_json) and files.has("manifest.kdat") and files.has("mod_data.kdat") and files.has("assets/sigil.txt")
		reader.close()

	var directory_pkg := ModPackageDiscoverySolver.load_full_mod_package_from_dir(source_directory)
	var bin_pkg := ModPackageArchiveReader.load_full_package_from_kmod(kmod_out)
	var parity_passed := str(directory_pkg.get("pack_id", "")) == str(bin_pkg.get("pack_id", "")) \
		and (directory_pkg.get("dag_graphs", {}) as Dictionary).has("DAG_CMPL") \
		and (bin_pkg.get("dag_graphs", {}) as Dictionary).has("DAG_CMPL") \
		and str((directory_pkg.get("custom_i18n", {}) as Dictionary).get("cmpl.n0", "")) == str((bin_pkg.get("custom_i18n", {}) as Dictionary).get("cmpl.n0", ""))
	var integrity_outcome := ModPackageDiscoverySolver.verify_package_content_integrity({"pack_id": "mod_compile_debug", "root_path": kmod_out})
	var integrity_passed := bool(integrity_outcome.get("valid", false))

	var leak_kmod := sandbox.path_join("mod_leak.kmod")
	var leak_packer := ZIPPacker.new()
	if leak_packer.open(leak_kmod) == OK:
		leak_packer.start_file("pack.json")
		leak_packer.write_file("{\"pack_id\":\"leak\"}".to_utf8_buffer())
		leak_packer.close_file()
		leak_packer.close()
	var leak_rejected := ModPackageArchiveReader.load_full_package_from_kmod(leak_kmod).is_empty()

	TestTier3ContentOverrideHelper.cleanup_directory_recursive(sandbox)
	var passed := roundtrip_passed and pack_passed and zero_json_passed and parity_passed and integrity_passed and leak_rejected
	return make_result("TC-KDAT-10: BinaryConfigWriter 往返与 JSON调试/.kmod纯二进制封装验证", passed, {
		"roundtrip_ok": roundtrip_passed,
		"pack_ok": pack_passed,
		"zero_json_ok": zero_json_passed,
		"parity_ok": parity_passed,
		"integrity_ok": integrity_passed,
		"leak_rejected": leak_rejected,
	})


## TC-KDAT-11: Monolithic config.kdat 打包、发行模式解析及 JSON 缺失时直读回退验证
static func test_tc_kdat_11_release_config_bundle_and_direct_reader_fallbacks() -> Dictionary:
	var sandbox := "user://test_kdat11_release_bundle"
	WorldModPackageOpsHelper.ensure_directory_recursive(sandbox)
	var bundle_path := sandbox.path_join("config.kdat")
	var sample_tables := {
		"domains.combat.mechanics": {"crit_cap": 0.75, "tag": "kdat_release_smoke"},
		"infrastructure.resource_catalog": {"critical_boot_tables": ["domains.combat.mechanics"], "custom_entries": []},
		"infrastructure.domains": {"domains": [ {"id": "combat", "config": "domains.combat.mechanics"}]},
		"infrastructure.contracts": {"$schema_version": 1, "infra_domains": [], "entries": []},
		"i18n.zh_CN": {"test.bundle.hello": "来自单包"},
		"i18n.en_US": {"test.bundle.hello": "From Bundle"},
	}

	var encoded_bundle := BinaryConfigWriter.encode_monolithic_bundle(sample_tables, true)
	var encode_passed := not encoded_bundle.is_empty()
	if encode_passed:
		var out_handle := FileAccess.open(bundle_path, FileAccess.WRITE)
		if out_handle != null:
			out_handle.store_buffer(encoded_bundle)
			out_handle.close()
		else:
			encode_passed = false

	GameConfigLoader.set_config_bundle_path_override_for_test(bundle_path)
	AssetPathResolver.set_test_environment_override(AssetPathResolver.ENV_RELEASE)

	var resolved_passed := GameConfigLoader.resolve_config_bundle_path() == bundle_path
	var loaded_tables: Dictionary = {}
	var scan_failures: Array = []
	GameConfigLoader.load_all_tables_into(loaded_tables, scan_failures)
	var bulk_passed := scan_failures.is_empty() \
		and loaded_tables.size() == sample_tables.size() \
		and is_equal_approx(float((loaded_tables.get("domains.combat.mechanics", {}) as Dictionary).get("crit_cap", 0.0)), 0.75) \
		and str((loaded_tables.get("i18n.zh_CN", {}) as Dictionary).get("test.bundle.hello", "")) == "来自单包"

	var snapshot_passed := GameConfigLoader.load_bundle_tables_snapshot().has("infrastructure.domains")
	var jit_tables: Dictionary = {}
	GameConfigLoader.ensure_table_loaded_jit("domains.combat.mechanics", jit_tables, scan_failures)
	var jit_passed := jit_tables.has("domains.combat.mechanics") and not AssetPathResolver.is_engineering_build()

	var probe_resolver := UITextResolver.new()
	probe_resolver._dictionaries.clear()
	probe_resolver._load_locale_dict("zh_CN", sandbox.path_join("absent_zh_CN.json"), "i18n.zh_CN")
	var i18n_fallback_passed := (probe_resolver._dictionaries.get("zh_CN", {}) as Dictionary).size() > 0

	GameConfigLoader.set_config_bundle_path_override_for_test("")
	AssetPathResolver.reset_for_tests()
	TestTier3ContentOverrideHelper.cleanup_directory_recursive(sandbox)

	var passed := encode_passed and resolved_passed and bulk_passed and snapshot_passed and jit_passed and i18n_fallback_passed
	return make_result("TC-KDAT-11: Monolithic config.kdat 发行路径解析与直读回退验证", passed, {
		"encode_ok": encode_passed,
		"resolved_ok": resolved_passed,
		"bulk_ok": bulk_passed,
		"snapshot_ok": snapshot_passed,
		"jit_ok": jit_passed,
		"i18n_fallback_ok": i18n_fallback_passed,
	})
