# ==============================================================================
# 模块归属: Frontend / UIInfrastructure
# 文件路径: res://frontend/ui_infrastructure/ui_audio_sink.gd
# 架构定位: Pooled AudioStreamPlayer Sink Subscribing UIAudioBridge
# 依赖与触发: 上游: AppRoot / AppBootstrap | 下游: UIAudioBridge, GameConfig (frontend.ui/ui_audio)
# 职责说明: 为 UIAudioBridge 提供预分配对象池音频播放宿，消费 play_sfx 与 play_stream 信号且热路径零堆分配。
# 退出语义与设计依据: 对象池复用零热分配契约 (ADV-PRF-002) 与信号对称退订清理原则
# ==============================================================================

## UIAudioSink：订阅 UIAudioBridge 的池化 UI 音效播放宿节点
class_name UIAudioSink
extends Node

const POOL_CAPACITY: int = 8
const DEFAULT_AUDIO_BUS: String = "Master"

var _player_pool: Array[AudioStreamPlayer] = []
var _next_cursor: int = 0
var _sfx_play_counts: Dictionary = {}
var _stream_cache: Dictionary = {}
var _is_bound: bool = false

func _ready() -> void:
	_ensure_pool_allocated()
	bind_bridge()

func _exit_tree() -> void:
	unbind_bridge()

func _notification(notification_type: int) -> void:
	if notification_type == NOTIFICATION_PREDELETE:
		unbind_bridge()
		for player_node in _player_pool:
			if player_node != null and is_instance_valid(player_node) and not player_node.is_inside_tree():
				player_node.free()
		_player_pool.clear()
		_stream_cache.clear()
		_sfx_play_counts.clear()

func _ensure_pool_allocated() -> void:
	if not _player_pool.is_empty():
		return
	var audio_config: Dictionary = GameConfig.get_dict("frontend.ui", "ui_audio", {})
	var target_bus: String = str(audio_config.get("default_bus", DEFAULT_AUDIO_BUS))
	for pool_index in range(POOL_CAPACITY):
		_allocate_channel_player(pool_index, target_bus)

func _allocate_channel_player(pool_index: int, target_bus: String) -> void:
	var player_node := AudioStreamPlayer.new()
	player_node.name = "UIAudioChannel_%d" % pool_index
	player_node.bus = target_bus
	add_child(player_node)
	_player_pool.append(player_node)

## 幂等绑定 UIAudioBridge 全局音效信号
func bind_bridge() -> void:
	_ensure_pool_allocated()
	if _is_bound:
		return
	var bridge := UIAudioBridge.get_instance()
	if not bridge.play_sfx.is_connected(_on_play_sfx):
		bridge.play_sfx.connect(_on_play_sfx)
	if not bridge.play_stream.is_connected(_on_play_stream):
		bridge.play_stream.connect(_on_play_stream)
	_is_bound = true

## 对称退订 UIAudioBridge 信号，防止悬空回调
func unbind_bridge() -> void:
	if not _is_bound:
		return
	var bridge := UIAudioBridge.get_instance()
	if bridge.play_sfx.is_connected(_on_play_sfx):
		bridge.play_sfx.disconnect(_on_play_sfx)
	if bridge.play_stream.is_connected(_on_play_stream):
		bridge.play_stream.disconnect(_on_play_stream)
	_is_bound = false

## 返回当前预分配音频通道池大小
func get_pool_capacity() -> int:
	return _player_pool.size()

## 查询指定音效类型的累计触发次数（供可观测测试验证）
func get_sfx_trigger_count(sfx_type: int) -> int:
	return int(_sfx_play_counts.get(sfx_type, 0))

func _acquire_player() -> AudioStreamPlayer:
	if _player_pool.is_empty():
		return null
	for scan_offset in range(_player_pool.size()):
		var slot_cursor: int = (_next_cursor + scan_offset) % _player_pool.size()
		var candidate_player: AudioStreamPlayer = _player_pool[slot_cursor]
		if candidate_player != null and is_instance_valid(candidate_player) and not candidate_player.playing:
			_next_cursor = (slot_cursor + 1) % _player_pool.size()
			return candidate_player
	var fallback_player: AudioStreamPlayer = _player_pool[_next_cursor]
	_next_cursor = (_next_cursor + 1) % _player_pool.size()
	return fallback_player

func _resolve_configured_stream(sfx_type: int) -> AudioStream:
	if _stream_cache.has(sfx_type):
		return _stream_cache[sfx_type] as AudioStream
	var audio_config: Dictionary = GameConfig.get_dict("frontend.ui", "ui_audio", {})
	var sfx_paths: Variant = audio_config.get("sfx_paths", {})
	if sfx_paths is Dictionary:
		var raw_path: String = str((sfx_paths as Dictionary).get(str(sfx_type), ""))
		if not raw_path.is_empty() and ResourceLoader.exists(raw_path):
			var loaded_stream := ResourceLoader.load(raw_path) as AudioStream
			_stream_cache[sfx_type] = loaded_stream
			return loaded_stream
	return null

func _on_play_sfx(sfx_type: int, volume_decibel: float) -> void:
	_sfx_play_counts[sfx_type] = int(_sfx_play_counts.get(sfx_type, 0)) + 1
	var player_node := _acquire_player()
	if player_node == null:
		return
	var stream_resource := _resolve_configured_stream(sfx_type)
	if stream_resource != null and DisplayServer.get_name() != "headless":
		player_node.stream = stream_resource
		player_node.volume_db = volume_decibel
		player_node.play()

func _on_play_stream(_sound_identifier: String, stream_resource: AudioStream, bus_name: String, volume_decibel: float) -> void:
	var player_node := _acquire_player()
	if player_node == null or stream_resource == null:
		return
	if AudioServer.get_bus_index(bus_name) >= 0:
		player_node.bus = bus_name
	player_node.stream = stream_resource
	player_node.volume_db = volume_decibel
	if DisplayServer.get_name() != "headless":
		player_node.play()
