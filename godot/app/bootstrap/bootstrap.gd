extends Node

const SETUP_REQUIRED_SCENE: PackedScene = preload("res://app/bootstrap/setup_required.tscn")
const APP_ROOT_SCENE_PATH := "res://app/host/app_root.tscn"
const EXPECTED_GODOT_VERSION := "4.8-stable"
const BRIDGE_DESCRIPTOR := "res://addons/mornlea_bridge/mornlea_bridge.gdextension"


func _runtime_profile() -> String:
	return "debug" if OS.has_feature("debug") else "release"


func _required_artifacts() -> Array:
	var linux := OS.get_name() == "Linux"
	var suffix := "so" if linux else "dylib"
	var bridge_platform := "linux-x86_64" if linux else "macos-universal"
	var profile := _runtime_profile()
	var bridge_root := "res://addons/mornlea_bridge/bin/%s/%s/" % [bridge_platform, profile]
	return [
		{"id": "project-bridge-extension", "path": BRIDGE_DESCRIPTOR},
		{"id": "project-bridge-library", "path": bridge_root + "libmornlea_godot." + suffix},
	]


func _ready() -> void:
	var target := _target_triple()
	var missing := _missing_artifacts()
	var mismatched := _identity_mismatches(target)
	var prepare_command := (
		"tools/godot/build-extension.sh --target %s --profile debug --verify" % target
	)
	if missing.is_empty() and mismatched.is_empty():
		if not ClassDB.class_exists("MornleaClientBridge"):
			mismatched.append("project-bridge-class")
		elif not ClassDB.class_exists("MornleaFramePacer"):
			mismatched.append("project-bridge-frame-pacer")
		elif not ClassDB.class_exists("MornleaAppRoot") or not ClassDB.class_exists("MornleaFeatureHost"):
			mismatched.append("project-host-classes")
		elif _handoff_to_host():
			print(
				(
					"[mornlea-bootstrap] state=ready target=%s missing=none mismatched=none"
					+ " host=rust session=host-owned"
				)
				% target
			)
			return
		else:
			mismatched.append("rust-host-load")
	var setup_required := SETUP_REQUIRED_SCENE.instantiate()
	add_child(setup_required)
	setup_required.configure(target, missing, mismatched, prepare_command)
	var missing_text := "none" if missing.is_empty() else ",".join(missing)
	var mismatched_text := "none" if mismatched.is_empty() else ",".join(mismatched)
	print(
		(
			"[mornlea-bootstrap] state=setup-required target=%s missing=%s mismatched=%s"
			+ " prepare=%s host=not-loaded network=not-started"
		)
		% [target, missing_text, mismatched_text, prepare_command]
	)


func _handoff_to_host() -> bool:
	var resource := ResourceLoader.load(APP_ROOT_SCENE_PATH, "PackedScene", ResourceLoader.CACHE_MODE_REUSE)
	if not resource is PackedScene:
		return false
	var app_root := (resource as PackedScene).instantiate()
	if app_root == null:
		return false
	add_child(app_root)
	return true


func _missing_artifacts() -> PackedStringArray:
	var missing := PackedStringArray()
	for artifact in _required_artifacts():
		if not FileAccess.file_exists(artifact.path):
			missing.append("%s@%s" % [artifact.id, artifact.path])
	return missing


func _identity_mismatches(target: String) -> PackedStringArray:
	var mismatched := PackedStringArray()
	var profile := _runtime_profile()
	var platform := "linux" if OS.get_name() == "Linux" else "macos"
	var selector := "%s.%s.%s" % [platform, profile, Engine.get_architecture_name()]
	var version := Engine.get_version_info()
	var patch: int = version.get("patch", -1)
	var actual_godot_version := (
		"%s.%s-%s" % [version.get("major", -1), version.get("minor", -1), version.get("status", "unknown")]
		if patch == 0
		else "%s.%s.%s-%s" % [version.get("major", -1), version.get("minor", -1), patch, version.get("status", "unknown")]
	)
	if actual_godot_version != EXPECTED_GODOT_VERSION:
		mismatched.append("godot-version")
	if target.begins_with("unsupported-"):
		mismatched.append("desktop-target")
	if FileAccess.file_exists(BRIDGE_DESCRIPTOR):
		if not _file_contains(BRIDGE_DESCRIPTOR, 'entry_symbol = "gdext_rust_init"'):
			mismatched.append("project-bridge-entry-symbol")
		if not _file_contains(BRIDGE_DESCRIPTOR, 'compatibility_minimum = "4.8"'):
			mismatched.append("project-bridge-godot-api")
		var bridge_platform := "linux-x86_64" if OS.get_name() == "Linux" else "macos-universal"
		var bridge_suffix := "so" if OS.get_name() == "Linux" else "dylib"
		var bridge_path := "%s/%s/libmornlea_godot.%s" % [bridge_platform, profile, bridge_suffix]
		if not _file_contains(BRIDGE_DESCRIPTOR, '%s = "res://addons/mornlea_bridge/bin/%s"' % [selector, bridge_path]):
			mismatched.append("project-bridge-target")
	return mismatched


func _file_contains(path: String, expected: String) -> bool:
	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		return false
	return file.get_as_text().contains(expected)


func _target_triple() -> String:
	if OS.get_name() == "Linux" and Engine.get_architecture_name() == "x86_64":
		return "x86_64-unknown-linux-gnu"
	if OS.get_name() != "macOS":
		return "unsupported-desktop-target"
	match Engine.get_architecture_name():
		"arm64":
			return "aarch64-apple-darwin"
		"x86_64":
			return "x86_64-apple-darwin"
		_:
			return "unsupported-desktop-target"
