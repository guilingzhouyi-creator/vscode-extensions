# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_event_driven_audio.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 39 事件驱动音频系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_event_driven_audio 测试契约
# ==============================================================================

## TestEventDrivenAudioDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 39 事件驱动音频系统单元测试
class_name TestEventDrivenAudioDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 39: 事件驱动音频调度与空间混音系统"

	results.append(_test_spatial_distance_attenuation_and_pan())
	results.append(_test_concurrency_polyphony_limiter())
	results.append(_test_four_track_bus_routing())
	# 新增：并发水位显式释放路径与 MOD 音效 URI 解析
	results.append(_test_sound_count_release_bounded())
	results.append(test_mod_audio_uri_resolution())

	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

static func _test_spatial_distance_attenuation_and_pan() -> Dictionary:
	var command = AudioDispatchCommandDTO.new(
		"sfx_forge_hammer", AudioDispatchCommandDTO.AudioBusTrack.SE, 1.0, 1.0, true, Vector2(10, 0), 20.0
	)
	var listener: Variant = Vector2(0, 0)
	var call_outcome = SpatialAudioSolver.evaluate_spatial_audio(command, listener, 1.0)

	# 距离 10m，最大 20m，衰减系数为 (1 - 10/20) = 0.5，右声道 pan 为 +0.5
	var vol_correct: Variant = is_equal_approx(call_outcome.effective_volume, 0.5)
	var pan_correct: Variant = is_equal_approx(call_outcome.pan, 0.5)

	var passed: Variant = call_outcome.play and vol_correct and pan_correct
	return {
		"test": "TC-AUDIO-01: 空间声学几何线性距离衰减与立体声水平声相",
		"passed": passed
	}

static func _test_concurrency_polyphony_limiter() -> Dictionary:
	var active_counts := {}
	var command := AudioDispatchCommandDTO.new("sfx_arrow_rain", AudioDispatchCommandDTO.AudioBusTrack.SE, 1.0)
	var bus_vols := { "SE": 0.8 }

	# 连续派发 4 次 -> 均成功
	for slot_index in range(4):
		AudioBusPipeline.dispatch_sound_event(active_counts, command, Vector2.ZERO, bus_vols, 4)

	# 第 5 次派发 -> 拦截 (CONCURRENCY_LIMIT_REACHED)
	var outcome_overflow = AudioBusPipeline.dispatch_sound_event(active_counts, command, Vector2.ZERO, bus_vols, 4)

	var passed: Variant = (active_counts.get("sfx_arrow_rain", 0) == 4) and (not outcome_overflow.dispatched) and (outcome_overflow.reason == "CONCURRENCY_LIMIT_REACHED")
	return {
		"test": "TC-AUDIO-02: 高频同音效并发播放截断与防爆音限流",
		"passed": passed
	}

static func _test_four_track_bus_routing() -> Dictionary:
	var command_bgm := AudioDispatchCommandDTO.new("bgm_valan_town", AudioDispatchCommandDTO.AudioBusTrack.BGM, 1.0)
	var command_se := AudioDispatchCommandDTO.new("sfx_potion_drink", AudioDispatchCommandDTO.AudioBusTrack.SE, 1.0)

	var bus_vols := { "BGM": 0.5, "SE": 0.9 }
	var active_counts := {}

	var case_bgm = AudioBusPipeline.dispatch_sound_event(active_counts, command_bgm, Vector2.ZERO, bus_vols)
	var case_se = AudioBusPipeline.dispatch_sound_event(active_counts, command_se, Vector2.ZERO, bus_vols)

	var passed: Variant = case_bgm.dispatched and (case_bgm.bus_track == "BGM") and is_equal_approx(case_bgm.volume, 0.5) and \
				 case_se.dispatched and (case_se.bus_track == "SE") and is_equal_approx(case_se.volume, 0.9)

	return {
		"test": "TC-AUDIO-03: 四轨独立音频总线路由与分路音量独立加权",
		"passed": passed
	}

## 并发水位显式释放路径（Inv-ON-4）——
## 释放后计数归零删键（永不 < 0）、同音效可再次派发（防止达限后永久拒播）
static func _test_sound_count_release_bounded() -> Dictionary:
	var active_counts := {}
	var command := AudioDispatchCommandDTO.new("sfx_loop_wind", AudioDispatchCommandDTO.AudioBusTrack.SE, 1.0)
	var bus_vols := { "SE": 0.8 }

	# 未派发过的 id 释放 → 安全无副作用
	AudioBusPipeline.release_sound_instance(active_counts, "never_played")
	var noop_passed: Variant = not active_counts.has("never_played")

	for slot_index in range(4):
		AudioBusPipeline.dispatch_sound_event(active_counts, command, Vector2.ZERO, bus_vols, 4)
	AudioBusPipeline.release_sound_instance(active_counts, "sfx_loop_wind")
	AudioBusPipeline.release_sound_instance(active_counts, "sfx_loop_wind")
	var mid_passed = active_counts.get("sfx_loop_wind", 0) == 2
	for next_slot_index in range(4):
		AudioBusPipeline.release_sound_instance(active_counts, "sfx_loop_wind")
	var released_passed: Variant = not active_counts.has("sfx_loop_wind")
	# 释放后同音效可再次派发（不再永久 CONCURRENCY_LIMIT_REACHED）
	var again = AudioBusPipeline.dispatch_sound_event(active_counts, command, Vector2.ZERO, bus_vols, 4)
	var passed: Variant = noop_passed and mid_passed and released_passed and again.dispatched
	return {
		"test": "TC-AUDIO-04: 并发水位显式释放（归零删键、释放后可再派发）",
		"passed": passed
	}

## 执行测试断言：test_mod_audio_uri_resolution
static func test_mod_audio_uri_resolution() -> Dictionary:
	GameConfig.apply_mod_overlay_tables({
		"domains.event_driven_audio.core": {
			"sound_registry": {
				"sfx_mod_gong": {"uri": "user://custom_audio/gong.wav"}
			}
		}
	}, ["mod_audio_uri_tc"])
	var from_registry := AudioBusPipeline.resolve_mod_audio_uri("sfx_mod_gong")
	var from_explicit := AudioBusPipeline.resolve_mod_audio_uri("sfx_mod_gong", "user://direct/override.ogg")
	var missing_uri := AudioBusPipeline.resolve_mod_audio_uri("nonexistent_sfx")
	GameConfig.clear_mod_overlay_tables()
	var passed := from_registry == "user://custom_audio/gong.wav" \
		and from_explicit == "user://direct/override.ogg" \
		and missing_uri.is_empty()
	return {
		"test": "TC-AUDIO-05: 音效资源 URI 解析（sound_registry 驱动与显式路径优先）",
		"passed": passed
	}
