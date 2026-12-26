extends Node

const CONFIG := {
	"limits": {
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
	},
	"hello_ms": 5000,
	"login_ms": 10000,
	"connector_capability": "1",
}


func _check(cond: bool, msg: String) -> bool:
	if not cond:
		print("Rust native lifecycle check failed: %s" % msg)
		get_tree().quit(1)
		return false
	return true


func _success(envelope: Variant, label: String) -> Variant:
	if typeof(envelope) != TYPE_DICTIONARY:
		_check(false, "%s not a dictionary" % label)
		return null
	var d := envelope as Dictionary
	if not _check(d.size() == 3 and d.get("ok") == true and d.get("error") == null, "%s failed: %s" % [label, d]):
		return null
	return d.get("value")


func _ready() -> void:
	var bridge := get_node("ClientBridge")
	var probe := get_node("BoundaryProbe")
	var token = _success(bridge.call("open_core", CONFIG), "open_core")
	if typeof(token) != TYPE_DICTIONARY:
		return
	if not _check(token.get("generation") == "1", "unexpected generation"):
		return
	var table = _success(bridge.call("family_table", token), "family_table")
	if typeof(table) != TYPE_DICTIONARY:
		return
	if not _check(table.get("producer") == "rust-client-core" and table.get("descriptors").size() == 10, "table mismatch"):
		return
	var malformed: Dictionary = token.duplicate()
	malformed["generation"] = "01"
	var refused: Dictionary = bridge.call("family_table", malformed)
	if not _check(refused.get("ok") == false and refused.get("error").get("class") == "InvalidInput", "malformed accepted"):
		return
	var panic_res: Dictionary = probe.call("panic_result")
	if not _check(panic_res.get("ok") == false and panic_res.get("error").get("class") == "Internal", "panic not contained"):
		return
	if _success(bridge.call("close", token), "close1") != null:
		return
	if _success(bridge.call("close", token), "close2") != null:
		return
	if not _check(probe.call("releases") == 1, "releases != 1"):
		return
	var replacement = _success(bridge.call("open_core", CONFIG), "reopen")
	if typeof(replacement) != TYPE_DICTIONARY:
		return
	if not _check(replacement.get("slot") == token.get("slot") and int(replacement.get("generation")) > int(token.get("generation")), "slot reuse mismatch"):
		return
	var stale: Dictionary = bridge.call("family_table", token)
	if not _check(stale.get("ok") == false and stale.get("error").get("class") == "InvalidState", "stale accepted"):
		return
	if _success(bridge.call("close", replacement), "close replacement") != null:
		return

	var host := get_node("FeatureHost")
	var endpoint := {"tag": "Tcp", "value": {"host": "127.0.0.1", "port": 1}}
	var identity := {
		"login": {
			"player_id": "01000000000040008000000000000000",
			"display_name": "NativeProbe",
			"view_distance": 8,
		}
	}
	var raw: String = host.call(
		"activate_rust_catalog",
		"res://tests/fixtures/catalogs/rust_runtime_probe.tres",
		"../ClientBridge",
		1,
		CONFIG,
		endpoint,
		identity,
	)
	var result = JSON.parse_string(raw)
	if not _check(typeof(result) == TYPE_DICTIONARY and result.get("ok") == true, "catalog failed: %s" % raw):
		return
	if not _check(host.call("active_count") == 3, "active_count != 3"):
		return
	host.call("deactivate_features")
	if not _check(host.call("active_count") == 0 and probe.call("releases") == 3, "deactivate release mismatch"):
		return
	host.call("deactivate_features")
	if not _check(probe.call("releases") == 3, "idempotent deactivate mismatch"):
		return
	print("[mornlea-rust-session] native-release=core")
	print("Rust native lifecycle check passed.")
	get_tree().quit(0)
