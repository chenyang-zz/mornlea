extends Node

var _frame: Variant = null
var _count := 0


func validate_feature(_feature_id: String) -> String:
	return ""


func bind_host(services_path: String) -> String:
	var bridge := get_node_or_null(services_path)
	return "" if bridge != null and bridge.has_method("open_core") else "missing core"


func activate_feature(_epoch: int) -> String:
	return ""


func reset_feature(_epoch: int) -> void:
	_frame = null


func apply_typed_frame(frame: Variant) -> void:
	if typeof(frame) != TYPE_DICTIONARY:
		push_error("the consumer did not receive an owned native Dictionary")
		return
	var dict := frame as Dictionary
	var families: Array = dict.get("families", [])
	if not dict.is_read_only() or families.is_empty() or not (families[0] as Dictionary).is_read_only():
		push_error("the consumer received a mutable Rust frame")
		return
	_frame = dict
	_count += 1


func frame_json() -> String:
	return "null" if _frame == null else JSON.stringify(_frame, "", true)


func applied_count() -> int:
	return _count


func deactivate_feature() -> void:
	_frame = null
	print("[mornlea-rust-session] host-release=consumer")
