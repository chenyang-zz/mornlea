extends SceneTree

# Stand-alone presentation fixture. Only the test sink confirms actions locally.
# Production requests always wait for the Rust inventory publication.
class Shortcuts extends Node:
	var handler: Callable

	func _input(event: InputEvent) -> void:
		handler.call(event)


var canvas: Control
var inventory := {"selected": 4, "hotbar": []}
var survival := {
	"health": 17, "hunger": 15, "armor_points": 13, "oxygen": 90, "saturation_zero": false
}
var extras := {
	"offhand": {"item": 56, "count": 1, "durability": 0},
	"experience": {"level": 12, "progress": 0.63},
	"left_handed": false, "attack": 0.55, "underwater": true
}
enum Screen { SURVIVAL, MOUNT, LOCATOR, CREATIVE, SPECTATOR }
var screen := Screen.SURVIVAL
var status := 0
var action := -1
var extended := true
var blocked := false
var caption: Label


func _initialize() -> void:
	_start.call_deferred()


func _start() -> void:
	RenderingServer.set_default_clear_color(Color("#253243"))
	caption = Label.new()
	caption.position = Vector2(32, 24)
	root.add_child(caption)
	canvas = load("res://features/ui/hud/canvas.tscn").instantiate()
	root.add_child(canvas)
	canvas.connect("slot_requested", _select, CONNECT_DEFERRED)
	canvas.connect("swap_requested", _swap, CONNECT_DEFERRED)
	canvas.connect("spectator_requested", _spectate, CONNECT_DEFERRED)
	for stack in [
		[1, 37, 0], [11, 1, 65], [3, 15, 0], [44, 12, 0], [10, 1, 15],
		[57, 8, 0], [36, 7, 0], [41, 14, 0], [2, 64, 0]
	]:
		inventory.hotbar.append({"item": stack[0], "count": stack[1], "durability": stack[2]})
	var shortcuts := Shortcuts.new()
	shortcuts.handler = _shortcut
	root.add_child(shortcuts)
	_publish()
	if "--verify" in OS.get_cmdline_user_args():
		await _verify()


func _context() -> Dictionary:
	match screen:
		Screen.MOUNT:
			return {"jump": {"charging": true, "progress": 0.62, "cooldown": false}}
		Screen.LOCATOR:
			return {"locator": [
				{"yaw": -36., "pitch": 1, "distance": 35., "color": 0xffc167},
				{"yaw": 22., "pitch": 0, "distance": 80., "color": 0x67d9be},
				{"yaw": 49., "pitch": -1, "distance": 160., "color": 0x96aaff}
			]}
		Screen.CREATIVE:
			return {"mode": "creative"}
		Screen.SPECTATOR:
			return {"mode": "spectator", "spectator": {"slots": [
				{"item": 1, "action": 10, "enabled": true, "label": "Follow players"},
				{"item": 11, "action": 11, "enabled": false, "label": "Teams unavailable"},
				{"item": 36, "action": 12, "enabled": true, "label": "Follow team"},
				null, null, null, null, null
			]}}
	return {}


func _vitals() -> Dictionary:
	var view := {}
	match status:
		1:
			view = {"poisoned": true, "hunger_effect": true, "absorption": 6}
		2:
			view = {"withered": true, "hardcore": true}
		3:
			view = {"frozen": true, "regeneration": true}
	if screen == Screen.MOUNT:
		view.mount = {"health": 26, "max_health": 34}
	return view


func _spectate(id: int) -> void:
	action = id
	_publish()


func _publish() -> void:
	var accepted = canvas.call("apply_hud", {
		"inventory": inventory, "survival": survival, "extras": extras if extended else {},
		"context": _context(), "vitals": _vitals()
	})
	if not accepted:
		push_error("HUD preview fixture rejected")
		quit(1)
	caption.text = "Mornlea   /   HUD fixture     •     Slot %d     •     %s\n" % [
		inventory.selected + 1, "Input blocked" if blocked else "Input enabled"
	]
	caption.text += "%s    C mode    V effects    A indicator    Tab extras    F swap    H mirror    M block    Esc exit" % Screen.keys()[screen]
	if screen == Screen.SPECTATOR:
		caption.text += "\n1–9 or middle click to open, select and confirm    Last action %d" % action


func _select(slot: int) -> void:
	inventory.selected = slot
	_publish()


func _swap() -> void:
	var old = inventory.hotbar[inventory.selected]
	inventory.hotbar[inventory.selected] = extras.offhand
	extras.offhand = old
	_publish()


func _shortcut(event: InputEvent) -> void:
	if not event is InputEventKey or not event.pressed or event.echo:
		return
	match event.keycode:
		KEY_ESCAPE:
			quit()
		KEY_C:
			screen = (screen + 1) % Screen.size() as Screen
		KEY_V:
			status = (status + 1) % 4
		KEY_A:
			extras.indicator = "hotbar" if extras.get("indicator", "crosshair") == "crosshair" else "crosshair"
		KEY_TAB:
			extended = not extended
		KEY_H:
			extras.left_handed = not extras.left_handed
		KEY_M:
			blocked = not blocked
			canvas.call("set_ui_blocked", blocked)
		_:
			return
	_publish()


func _verify() -> void:
	await process_frame
	# The physical 3 key produces a quote on French AZERTY without Shift.
	for code in [KEY_QUOTEDBL, KEY_F, KEY_H, KEY_M, KEY_1, KEY_M, KEY_TAB, KEY_F,
		KEY_TAB, KEY_C, KEY_V, KEY_C, KEY_V, KEY_C, KEY_V, KEY_C, KEY_1, KEY_1, KEY_1
	]:
		var key := InputEventKey.new()
		key.pressed = true
		key.keycode = code
		if code == KEY_QUOTEDBL:
			key.physical_keycode = KEY_3
		root.push_input(key, true)
		await process_frame
		if code == KEY_QUOTEDBL and inventory.selected != 2:
			push_error("Physical number row did not select slot 3")
			quit(1)
			return
	if (
		inventory.selected != 2 or inventory.hotbar[2].item != 56
		or not extended or blocked or not extras.left_handed or action != 10
	):
		push_error("Preview intent routing failed")
		quit(1)
		return
	print("HUD preview input passed.")
	quit(0)
