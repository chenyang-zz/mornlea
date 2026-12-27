extends SceneTree

var failures: Array[String] = []


func _initialize() -> void:
	call_deferred("_run")


func _check(ok: bool, message: String) -> void:
	if not ok:
		failures.append(message)
		push_error(message)


func _run() -> void:
	var probe = ClassDB.instantiate("MornleaTexturePackProbe")
	_check(probe != null, "MornleaTexturePackProbe class is unavailable")
	if probe == null:
		quit(1)
		return

	var base_dir := ProjectSettings.globalize_path("res://../assets/packs/pastelcraft")
	var base_res: Dictionary = probe.call("probe_pack", base_dir)
	_check(bool(base_res.get("ok", false)), "Pastelcraft pack failed: %s" % str(base_res.get("error", "")))
	_check(bool(base_res.get("equal_to_base", false)), "Pastelcraft pack output differed from bundled atlas")
	_check(int(base_res.get("layers", 0)) >= 179, "Unexpected layer count: %s" % str(base_res.get("layers", 0)))

	var bad_dir := ProjectSettings.globalize_path("res://tests/fixtures/texture_packs/bad_size")
	var bad_res: Dictionary = probe.call("probe_pack", bad_dir)
	_check(not bool(bad_res.get("ok", true)), "Bad size pack should have been rejected")
	var err := str(bad_res.get("error", ""))
	_check(err.contains("stone"), "Bad size error should mention stone, got: %s" % err)

	if failures.is_empty():
		print("Texture pack probe checks passed.")
	quit(0 if failures.is_empty() else 1)
