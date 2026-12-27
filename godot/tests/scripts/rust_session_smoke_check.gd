extends Node

const LIMITS := {
	"queued_input_events": "128",
	"inbound_observations": "8192",
	"inbound_bytes": "8388608",
	"outbound_commands": "4104",
	"outbound_bytes": "8388608",
	"prediction_journal": "256",
	"message_work": "4096",
	"mesh_work": "4096",
	"preparation_results": "4096",
	"preparation_bytes": "67108864",
	"family_records": "4096",
	"frame_bytes": "8388608",
}
const FAMILIES := [
	"session",
	"input",
	"terrain",
	"actors",
	"player-view",
	"inventory-ui",
	"world-ui",
	"audio-cues",
	"lifecycle",
	"diagnostics",
]

var _finished := false
var _phase := "first"
var _deadline_ms := 0
var _seen: Dictionary = {}
var _admitted := false
var _submitted := false
var _prepared := false
var _retained: Variant = null
var _retained_json := ""
var _output_path := ""
var _source := ""
var _contract := ""
var _bridge: Node = null
var _host: Node = null
var _probe: Node = null
var _consumer: Node = null
var _token: Dictionary = {}
var _epoch := ""


func _fail(reason: String) -> void:
	if _finished:
		return
	_finished = true
	print("Rust session smoke failed: %s" % reason)
	if not _output_path.is_empty():
		var file := FileAccess.open(_output_path, FileAccess.WRITE)
		if file != null:
			file.store_string(JSON.stringify({"ok": false, "error": reason}) + "\n")
	get_tree().quit(1)


func _expect(cond: bool, reason: String) -> bool:
	if not cond:
		_fail(reason)
		return false
	return true


func _success(envelope: Variant, label: String) -> Variant:
	if typeof(envelope) != TYPE_DICTIONARY:
		_fail("%s is not a Dictionary" % label)
		return null
	var d := envelope as Dictionary
	if not _expect(d.size() == 3 and d.get("ok") == true and d.get("error") == null, "%s failed: %s" % [label, d]):
		return null
	return d.get("value")


func _ready() -> void:
	print("[mornlea-lifecycle] host-init=app")
	_deadline_ms = Time.get_ticks_msec() + 35000
	var options: Dictionary = {}
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--mornlea-rust-"):
			var idx := arg.find("=")
			if not _expect(idx > 0, "malformed option: %s" % arg):
				return
			var key := arg.substr(0, idx)
			if not _expect(not options.has(key), "duplicate option: %s" % key):
				return
			options[key] = arg.substr(idx + 1)
	if not _expect(options.has("--mornlea-rust-server"), "missing server"):
		return
	var address: String = options["--mornlea-rust-server"]
	var sep := address.rfind(":")
	if not _expect(sep > 0, "bad address"):
		return
	var host_ip := address.substr(0, sep)
	var port_text := address.substr(sep + 1)
	var port := int(port_text)
	if not _expect(host_ip == "127.0.0.1" and port >= 1 and port <= 65535, "invalid server"):
		return
	_source = options.get("--mornlea-rust-source", "")
	_contract = options.get("--mornlea-rust-contract", "")
	_output_path = options.get("--mornlea-rust-report", "")
	_bridge = get_node("ClientBridge")
	_host = get_node("FeatureHost")
	_probe = get_node("BoundaryProbe")
	var config := {
		"limits": LIMITS,
		"hello_ms": 5000,
		"login_ms": 10000,
		"connector_capability": "1",
	}
	var endpoint := {"tag": "Tcp", "value": {"host": host_ip, "port": port}}
	var identity := {
		"login": {
			"player_id": "01000000000040008000000000000000",
			"display_name": "NativeSession",
			"view_distance": 2,
		}
	}
	var raw: String = _host.call(
		"activate_rust_catalog",
		"res://tests/fixtures/catalogs/rust_runtime_probe.tres",
		"../ClientBridge",
		1,
		config,
		endpoint,
		identity,
	)
	var activated = JSON.parse_string(raw)
	if not _expect(typeof(activated) == TYPE_DICTIONARY and activated.get("ok") == true and _host.call("active_count") == 3, "activation failed: %s" % raw):
		return
	if not _exercise_mining_overlay():
		return
	_consumer = _host.get_node("RustRuntimeProbe")
	var tok = _success(_probe.call("current_token"), "current_token")
	if typeof(tok) != TYPE_DICTIONARY:
		return
	_token = tok
	var table = _success(_bridge.call("family_table", _token), "family_table")
	if typeof(table) != TYPE_DICTIONARY:
		return
	if not _expect(table.get("producer") == "rust-client-core", "wrong producer"):
		return
	var descriptors: Array = table.get("descriptors", [])
	if not _expect(descriptors.size() == FAMILIES.size(), "wrong descriptor count"):
		return
	for i in range(FAMILIES.size()):
		if not _expect(descriptors[i].get("logical_name") == FAMILIES[i] and descriptors[i].get("numeric_id") == i + 1, "descriptor order mismatch"):
			return
	_epoch = str(_host.call("rust_session_epoch"))
	if not _expect(int(_epoch) > 0, "invalid epoch"):
		return
	var initial = _success(_bridge.call("pull_typed_frame", _token, _epoch), "initial pull")
	if typeof(initial) != TYPE_DICTIONARY:
		return
	_observe(initial)


func _process(_delta: float) -> void:
	if _finished:
		return
	if not _expect(Time.get_ticks_msec() < _deadline_ms, "timeout phase=%s seen=%s admitted=%s prepared=%s" % [_phase, _seen.keys(), _admitted, _prepared]):
		return
	var raw: String = _consumer.call("frame_json")
	if raw == "null":
		return
	var frame = JSON.parse_string(raw)
	if typeof(frame) != TYPE_DICTIONARY:
		return
	if not _observe(frame):
		return
	if not _admitted:
		return
	if _phase == "first":
		if not _submitted:
			if _submit():
				_submitted = true
			return
		if _prepared and _seen.size() == FAMILIES.size():
			_reset()
	elif _phase == "reset" and _prepared:
		_finish()


func _exit_tree() -> void:
	if _finished:
		print("[mornlea-lifecycle] host-deinit=features")
		print("[mornlea-lifecycle] host-deinit=bridge")


func _exercise_mining_overlay() -> bool:
	var overlay := _host.get_node("MiningOverlay")
	var mesh := overlay.get_node("Crack")
	var material = mesh.call("get_material_override")
	if not _expect(mesh.call("is_visible") == false, "crack initially visible"):
		return false
	var preview := overlay.get_node("PrepareCrack")
	if not _expect(preview.call("is_using_own_world_3d") == true and preview.call("is_queued_for_deletion") == true, "preview warmup mismatch"):
		return false
	var sample := preview.get_node("Sample")
	if not _expect(sample.call("get_mesh").get_instance_id() == mesh.call("get_mesh").get_instance_id(), "mesh mismatch"):
		return false
	if not _expect(sample.call("get_material_override").get_instance_id() == material.get_instance_id(), "material mismatch"):
		return false
	var target := {"x": -7, "y": 8, "z": 9}
	var apply_overlay := func(tag: String, value: Variant) -> void:
		overlay.call("apply_typed_frame", {
			"families": [
				{"key": {"logical_name": "session"}, "records": [{"phase": "Admitted", "terminal": null}]},
				{"key": {"logical_name": "player-view"}, "records": [{"mining_feedback": {"tag": tag, "value": value}}]},
			]
		})
	for stage in [0, 9]:
		apply_overlay.call("Crack", {"target": target, "stage": stage})
		if not _expect(mesh.call("is_visible") == true and material.call("get_shader_parameter", "stage") == stage, "crack stage %d failed" % stage):
			return false
	apply_overlay.call("Broken", target)
	if not _expect(mesh.call("is_visible") == false, "broken did not hide"):
		return false
	apply_overlay.call("Crack", {"target": target, "stage": 4})
	if not _expect(mesh.call("is_visible") == true, "crack 4 failed"):
		return false
	overlay.call("set_ui_blocked", true)
	apply_overlay.call("Crack", {"target": target, "stage": 5})
	if not _expect(mesh.call("is_visible") == false, "ui_blocked did not hide"):
		return false
	overlay.call("set_ui_blocked", false)
	if not _expect(mesh.call("is_visible") == false, "unblock revealed stale crack"):
		return false
	apply_overlay.call("Crack", {"target": target, "stage": 5})
	if not _expect(mesh.call("is_visible") == true, "crack 5 failed"):
		return false
	apply_overlay.call("Idle", null)
	return _expect(mesh.call("is_visible") == false, "idle did not hide")


func _observe(frame: Dictionary) -> bool:
	if not _expect(str(frame.get("session_epoch")) == _epoch, "epoch mismatch"):
		return false
	var families: Array = frame.get("families", [])
	if not _expect(families.size() == FAMILIES.size(), "family count mismatch"):
		return false
	for i in range(FAMILIES.size()):
		var family: Dictionary = families[i]
		var name: String = family.get("key", {}).get("logical_name", "")
		if not _expect(name == FAMILIES[i], "family order mismatch: %s" % name):
			return false
		var records: Array = family.get("records", [])
		if not records.is_empty():
			_seen[name] = true
		for record in records:
			if not _expect(str(record.get("header", {}).get("epoch")) == _epoch, "record epoch mismatch"):
				return false
			if name == "session":
				if not _expect(record.get("terminal") == null, "unexpected terminal"):
					return false
				if record.get("phase") == "Admitted":
					_admitted = true
			elif name == "terrain":
				if record.get("resource") != null:
					_prepared = true
			elif name == "diagnostics":
				var prod: Dictionary = record.get("producer", {})
				if not _expect(prod.get("source_sha") == _source and prod.get("contract_sha") == _contract, "producer sha mismatch"):
					return false
	return true


func _submit() -> bool:
	var actions := [
		{
			"intent": {
				"tag": "PlayerInput",
				"value": {
					"movement": {"move_x": 1, "move_z": 0, "jump": false},
					"look": {"yaw": 0.0, "pitch": -0.5},
					"actions": {
						"primary": false,
						"eating": false,
						"sprinting": false,
						"sneaking": false,
					},
				},
			},
			"container": null,
			"crafting": null,
		},
		{
			"intent": {"tag": "SelectHotbar", "value": {"slot": 2}},
			"container": null,
			"crafting": null,
		},
		{
			"intent": {"tag": "Chat", "value": {"text": "native lifecycle"}},
			"container": null,
			"crafting": null,
		},
	]
	var receipt = _success(
		_bridge.call("submit_typed_input", _token, _epoch, {"epoch": _epoch, "actions": actions}),
		"submit_typed_input",
	)
	if typeof(receipt) != TYPE_DICTIONARY:
		return false
	return _expect(receipt.get("tag") == "Queued" and int(receipt.get("value", {}).get("sequenced_count", 0)) == 2, "unexpected receipt")


func _reset() -> void:
	if not _expect(_host.get_node_or_null("MiningOverlay/PrepareCrack") == null, "PrepareCrack leaked before reset"):
		return
	_retained = _bridge.call("pull_typed_frame", _token, _epoch)
	var full = _success(_retained, "retained pull")
	if typeof(full) != TYPE_DICTIONARY:
		return
	_retained_json = JSON.stringify(full, "", true)
	var ui: Dictionary = _bridge.call("pull_ui_frame", _token, _epoch)
	var ui_val = _success(ui, "pull_ui_frame")
	if typeof(ui_val) != TYPE_DICTIONARY:
		return
	if not _expect(ui_val.is_read_only() and ui_val.get("families")[0].get("key").is_read_only(), "ui frame not read-only"):
		return
	var ui_expected_names := ["session", "input", "player-view", "inventory-ui", "world-ui"]
	var ui_names: Array = []
	for f in ui_val.get("families"):
		ui_names.append(f.get("key").get("logical_name"))
	if not _expect(ui_names == ui_expected_names, "ui families mismatch: %s" % [ui_names]):
		return
	var old := _epoch
	_host.call("reset_features", 2)
	if not _expect(_host.get_node_or_null("MiningOverlay/PrepareCrack") == null, "PrepareCrack reappeared after reset"):
		return
	_epoch = str(_host.call("rust_session_epoch"))
	if not _expect(int(_epoch) > int(old), "epoch did not advance"):
		return
	var stale: Dictionary = _bridge.call("step", _token, old, {"messages": 64, "meshes": 32, "far_terrain": true})
	if not _expect(stale.get("ok") == false and stale.get("error").get("class") == "StaleEpoch", "stale step accepted"):
		return
	if not _expect(JSON.stringify(_success(_retained, "retained recheck"), "", true) == _retained_json, "retained frame mutated"):
		return
	_phase = "reset"
	_admitted = false
	_prepared = false


func _finish() -> void:
	_host.call("deactivate_features")
	if not _expect(_host.call("active_count") == 0, "active_count != 0"):
		return
	if not _expect(_consumer.call("frame_json") == "null", "consumer retained frame"):
		return
	if not _expect(_probe.call("releases") == 1, "releases != 1"):
		return
	if _success(_bridge.call("close", _token), "idempotent close") != null:
		return
	if not _expect(_probe.call("releases") == 1, "double release"):
		return
	var stale: Dictionary = _bridge.call("family_table", _token)
	if not _expect(stale.get("ok") == false and stale.get("error").get("class") == "InvalidState", "closed token accepted"):
		return
	if not _expect(JSON.stringify(_success(_retained, "retained after close"), "", true) == _retained_json, "retained frame corrupted after close"):
		return
	print("[mornlea-rust-session] native-release=core")
	var result := {
		"ok": true,
		"source_sha": _source,
		"contract_sha": _contract,
		"families": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
		"resets": 1,
		"reconnects": 1,
		"inputs": 1,
		"preparation": true,
		"release_order": true,
		"retained_frame": true,
	}
	var file := FileAccess.open(_output_path, FileAccess.WRITE)
	if not _expect(file != null, "cannot open report output"):
		return
	file.store_string(JSON.stringify(result, "", true) + "\n")
	file.close()
	_finished = true
	print("[mornlea-rust-session] session=complete")
	get_tree().quit(0)
