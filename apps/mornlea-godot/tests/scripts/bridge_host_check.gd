extends Node


func _ready() -> void:
	var bridge := get_node_or_null("ClientBridge")
	var host := get_node_or_null("FeatureHost")
	var failures: Array[String] = []
	_expect(bridge != null, "ClientBridge node is missing", failures)
	_expect(host != null, "FeatureHost node is missing", failures)
	if bridge != null:
		_expect(bridge.call("godot_api_major") == 4, "Godot API major mismatch", failures)
		_expect(bridge.call("godot_api_minor") == 7, "Godot API minor mismatch", failures)
		_expect(bridge.call("godot_rust_version") == "0.5.5", "godot-rust version mismatch", failures)
		_expect(bridge.call("supports_godot_api", 4, 7) == true, "Godot API 4.7 rejected", failures)
		_expect(bridge.call("supports_godot_api", 4, 6) == false, "wrong Godot API accepted", failures)
		_expect(bridge.call("lifecycle_stage") == "main-loop", "lifecycle stage mismatch", failures)
		for method in ["open_core", "pull_scene_frame", "present_terrain"]:
			_expect(bridge.has_method(method), "Rust facade method is missing: %s" % method, failures)
	for cls_name in ["MornleaAppRoot", "MornleaFeatureHost", "MornleaHudBar", "MornleaWorldFeature"]:
		_expect(ClassDB.class_exists(cls_name), "Rust host class is missing: %s" % cls_name, failures)
	if not failures.is_empty():
		for failure in failures:
			print("Rust bridge host check failed: %s" % failure)
		get_tree().quit(1)
		return
	print("Rust bridge host check passed.")
	get_tree().quit(0)


func _expect(condition: bool, message: String, failures: Array[String]) -> void:
	if not condition:
		failures.append(message)
