extends SceneTree

# The adapter only knows the intent sink. No bridge or server is instantiated.
class Host extends Node:
	var requests: Array[int] = []
	var accept := true

	func select_hotbar(slot: int) -> bool:
		requests.append(slot)
		return accept


var failures: Array[String] = []
var swaps := 0


func _initialize() -> void:
	call_deferred("_run")


func _check(ok: bool, message: String) -> void:
	if not ok:
		failures.append(message)
		push_error(message)


func _family(id: String, records: Array) -> Dictionary:
	return {"key": {"logical_name": id}, "records": records}


func _record(tag: String, value: Dictionary, operation := "Upsert") -> Dictionary:
	return {"header": {"operation": operation}, "view": {"tag": tag, "value": value}}


func _mouse(button: MouseButton, x := 0, factor := 1.0) -> void:
	var mouse := InputEventMouseButton.new()
	mouse.pressed = true
	mouse.button_index = button
	mouse.position = Vector2(x, 690)
	mouse.factor = factor
	root.push_input(mouse, true)


func _key(code: Key, echo := false) -> void:
	var key := InputEventKey.new()
	key.pressed = true
	key.keycode = code
	key.echo = echo
	root.push_input(key, true)


func _run() -> void:
	root.size = Vector2i(1280, 720)
	await process_frame
	var host := Host.new()
	root.add_child(host)
	var bar := load("res://features/ui/hud/bar.tscn").instantiate() as Control
	host.add_child(bar)
	var canvas := bar.get_node("Canvas") as Control
	canvas.connect("swap_requested", func(): swaps += 1)
	_check(bar.call("bind_host", str(host.get_path())) == "", "HUD could not bind to sink")
	bar.call("activate_feature", 1)
	_mouse(MOUSE_BUTTON_WHEEL_UP)
	var slots := []
	for id in [1, 10, 3, 0, 11, 0, 36, 41, 2]:
		var remaining = {10: 99, 11: 49}.get(id, 0)
		var count = {0: 0, 3: 24, 36: 12, 41: 64}.get(id, 1)
		slots.append({"item": id, "count": count, "durability": remaining})
	var session := _family("session", [{"phase": "Admitted", "terminal": null}])
	var inventory := {"selected": 3, "hotbar": slots}
	var survival := {
		"health": 7, "hunger": 5, "armor_points": 7, "oxygen": 90, "saturation_zero": false
	}
	var frame := {"families": [
		session, _family("inventory-ui", [_record("Inventory", inventory)]),
		_family("world-ui", [_record("Survival", survival)])
	]}
	bar.call("apply_typed_frame", frame)
	bar.call("apply_typed_frame", {"families": [session]})
	_key(KEY_3)
	_key(KEY_3, true)
	_mouse(MOUSE_BUTTON_LEFT, 366)
	_mouse(MOUSE_BUTTON_LEFT, 460)
	_mouse(MOUSE_BUTTON_WHEEL_UP, 0, 0.5)
	_mouse(MOUSE_BUTTON_WHEEL_UP, 0, 0.5)
	_check(host.requests == [2, 1, 0], "Next gesture did not follow pending input")
	_check(not canvas.is_processing(), "Initial inventory and pending input should stay idle")
	_key(KEY_F)
	_check(swaps == 0, "Swap enabled without offhand capability")
	bar.call("set_ui_blocked", true)
	_key(KEY_9)
	_mouse(MOUSE_BUTTON_WHEEL_UP)
	bar.call("set_ui_blocked", false)
	for tag in ["Chest", "Closed"]:
		bar.call("apply_typed_frame", {"families": [
			session, _family("inventory-ui", [_record(tag, {})])
		]})
		_key(KEY_8)
	_check(host.requests == [2, 1, 0, 7], "Menu or container captured input incorrectly")
	inventory.selected = 4
	bar.call("apply_typed_frame", frame)
	_check(canvas.is_processing(), "Confirmed selection should display the item name")
	_mouse(MOUSE_BUTTON_WHEEL_DOWN)
	bar.call("reset_feature", 2)
	_key(KEY_8)
	_check(not canvas.is_processing(), "Reset left stale effects")
	bar.call("apply_typed_frame", frame)
	bar.call("apply_typed_frame", {"families": [
		session, _family("inventory-ui", [_record("Inventory", {}, "Remove")])
	]})
	_key(KEY_7)
	bar.call("apply_typed_frame", frame)
	session.records[0].phase = "Disconnected"
	bar.call("apply_typed_frame", frame)
	_mouse(MOUSE_BUTTON_WHEEL_DOWN)
	_check(host.requests == [2, 1, 0, 7, 5], "Reset, removal or disconnect leaked input")
	session.records[0].phase = "Admitted"
	bar.call("apply_typed_frame", frame)
	host.accept = false
	_mouse(MOUSE_BUTTON_WHEEL_DOWN)
	await process_frame
	host.accept = true
	_mouse(MOUSE_BUTTON_WHEEL_DOWN)
	_check(host.requests.slice(-2) == [5, 5], "Rejected request changed the scroll base")
	bar.call("deactivate_feature")

	# Exercise the exact same canvas with a stand-alone UI producer.
	var standalone := load("res://features/ui/hud/canvas.tscn").instantiate() as Control
	root.add_child(standalone)
	standalone.connect("swap_requested", func(): swaps += 1)
	var selected: Array[int] = []
	standalone.connect("slot_requested", func(n): selected.append(n))
	var extras := {
		"experience": {"level": 12, "progress": 0.45},
		"offhand": slots[0], "attack": 0.6, "left_handed": true, "underwater": true
	}
	_check(standalone.call("apply_hud", {
		"inventory": inventory, "survival": survival, "extras": extras
	}), "Standalone view rejected a valid HUD")
	extras.erase("left_handed")
	extras.left_handed = false
	_check(standalone.call("apply_hud", {"extras": extras}), "Changing hands failed")
	_key(KEY_F)
	_check(swaps == 1, "Offhand did not emit a swap")
	_check(not standalone.call("apply_hud", {
		"inventory": {}, "extras": {"attack": 1.5}
	}), "Invalid partial patch accepted")
	_mouse(MOUSE_BUTTON_WHEEL_DOWN)
	_check(selected == [5], "Invalid patch modified the last valid view")
	_check(standalone.call("apply_hud", {"extras": {}}), "Could not remove capabilities")
	_key(KEY_F)
	_check(swaps == 1, "Disabled offhand still requested swaps")
	slots[2].count += 1
	slots[5] = slots[4]
	_check(standalone.call("apply_hud", {"inventory": inventory}), "Pickup rejected")
	_check(standalone.is_processing(), "Pickup should animate")
	await create_timer(2.15).timeout
	_check(not standalone.is_processing(), "Pickup animation did not settle")
	# Identical stacks in adjacent slots must not restart the highlight.
	inventory.selected = 5
	_check(standalone.call("apply_hud", {"inventory": inventory}), "Matching stack rejected")
	_check(not standalone.is_processing(), "Identical stack restarted the label")
	inventory.selected_name = "Renamed"
	_check(standalone.call("apply_hud", {"inventory": inventory}), "Display name rejected")
	_check(standalone.is_processing(), "Renaming a stack did not start its label")
	_extensions(standalone, inventory, survival)
	if failures.is_empty():
		print("HUD adapter, standalone effects, capabilities, input and reset passed.")
	quit(0 if failures.is_empty() else 1)


func _extensions(canvas: Control, inventory: Dictionary, survival: Dictionary) -> void:
	var choices: Array[int] = []
	var bubbles: Array[Vector2] = []
	var reentrant_ready: Array[bool] = []
	canvas.connect("spectator_requested", func(id): choices.append(id))
	canvas.connect("bubble_popped", func(v, p):
		bubbles.append(Vector2(v, p))
		canvas.call("reject_slot", 0)
		reentrant_ready.append(bool(canvas.call("assets_ready")))
	)
	for invalid in [
		{"vitals": {"max_health": 1}}, {"vitals": {"max_air": 0}},
		{"context": {"mode": "invalid"}}, {"context": {"spectator": {"slots": [null]}}},
		{"context": {"jump": {"charging": true, "progress": 1.2, "cooldown": false}}},
		{"extras": {"indicator": "bad"}}, {"extras": {"attack_delay": NAN}}
	]:
		_check(not canvas.call("apply_hud", invalid), "Invalid optional view accepted")
	var actions := [
		{"item": 1, "label": "Follow", "enabled": true, "action": 12},
		{"item": 3, "label": "Locked", "enabled": false, "action": 14},
		{"item": 2, "label": "Next", "enabled": true, "action": 15},
		null, null, null, null, null
	]
	var observer := {"mode": "spectator", "spectator": {"slots": actions}}
	_check(canvas.call("apply_hud", {"inventory": {}, "context": observer}), "Observer rejected")
	_mouse(MOUSE_BUTTON_MIDDLE)
	_key(KEY_1)
	_mouse(MOUSE_BUTTON_WHEEL_DOWN)
	_mouse(MOUSE_BUTTON_MIDDLE)
	_check(choices == [15], "Spectator did not skip disabled action")
	_key(KEY_9)
	_key(KEY_9)
	_check(not canvas.is_processing(), "Closing spectator menu left an animation")
	_check(canvas.call("apply_hud", {"extras": {"hide_hud": true}}), "Hiding spectator HUD failed")
	_key(KEY_1)
	_mouse(MOUSE_BUTTON_MIDDLE)
	_check(choices == [15], "Hidden HUD still accepted spectator input")
	_check(canvas.call("apply_hud", {"extras": {}}), "Restoring spectator HUD failed")
	survival.oxygen = 91
	_check(canvas.call("apply_hud", {
		"context": {}, "survival": survival, "inventory": inventory,
		"extras": {"underwater": true, "attack": 0.5, "indicator": "crosshair"},
		"vitals": {"absorption": 4, "regeneration": true}
	}), "Returning to survival failed")
	survival.armor_points = 9
	canvas.call("apply_hud", {"survival": survival})
	_check(bubbles.size() == 1, "Burst sound was missed or duplicated")
	_check(reentrant_ready == [true], "Re-entrant HUD call inside bubble_popped failed")
	var image := Image.create_empty(8, 8, false, Image.FORMAT_RGBA8)
	image.fill(Color.TEAL)
	var texture := ImageTexture.create_from_image(image)
	var tile := AtlasTexture.new()
	tile.atlas = texture
	tile.region = Rect2(0, 0, 4, 4)
	_check(canvas.call("set_hud_sprites", {"hotbar": texture, "item/1": tile}), "Skin rejected")
	_check(not canvas.call("set_hud_sprites", {"item/1": 123}), "Invalid sprite accepted")
	_check(canvas.call("set_hud_sprites", {}), "Resetting sprite overrides failed")
	canvas.call("clear_hud")
	_check(not canvas.is_processing(), "Clearing effects did not stop processing")
