extends Node3D
## Match scene root. Pulls one state Dictionary per frame from the source
## and hands it to MatchView (HUD, overlays, audio, input) and the world
## effects; forwards the view's intents back to the source.
##
## S3: both scenes get a VehicleView (vehicle MultiMesh batches) and a
## VehicleFx (muzzle flashes, tracers, sparks, fires, wreck smoke, dust,
## engine loops), made here so neither scene file needs them; both draw
## from the state's `vehicles`, `shells` and `effects`.
##
## Two sources share the interface (get_state, handle_intent, height_at):
## - match.tscn: FrontlineMatch, the Rust bridge running the real sim
##   (started here from Session.match_setup()), with WorldFx for woods,
##   flags and explosions;
## - match_mock.tscn: MockMatchSource and MockWorld (HUD work and tests).
##
## --capture_setup (see Session) stages a screenshot on the mock (S5a:
## "s5a_ammo", a squad card with rounds and LOW / DRY tags; S5b:
## "s5b_mortars", the fire-mission tool armed on an enemy squad with an
## observer in the link, "s5b_card", a mortar ranging in on an observed
## mission, selected, with its card and link line): "hud",
## "throw", "rotated" / "rotated_45" (minimap turning with the camera,
## yaw 30° / 45°), "north_up" (minimap locked north-up), "docked" (minimap
## bottom-left), "dig", "pause" or "end". --autoplay adds match/autoplay.gd,
## --autoplay_scene match/autoplay_scene.gd (S3 staged scenes).
##
## Net mode (S2, Session.net_mode): the bridge source gets the lobby's link
## through attach_net(Session.net) (the bridge's FrontlineNet) before
## start_match, runs at 1x, and puts `net`, `pending_orders` and the
## players' names in its own state (docs/net_api.md,
## crates/godot-bridge/README.md). With the mock net (the screenshot
## stages and the UI tests) this script merges MockNet.match_state() into
## the mock source's state and reports orders and pauses to it, so the whole
## net presenter also runs on match_mock.tscn. Net screenshot stages: "net_ok",
## "net_unstable", "net_pending", "net_desync", "net_waiting",
## "net_reconnecting", "net_paused", "net_paused_by_them", "net_disconnect".

const AUTOPLAY := preload("res://match/autoplay.gd")
const AUTOPLAY_SCENE := preload("res://match/autoplay_scene.gd")

@onready var view: MatchView = $View
@onready var camera: Camera3D = $Camera
@onready var source: Node = $Source
@onready var mock_world: Node3D = get_node_or_null(^"MockWorld")
@onready var world_fx: Node3D = get_node_or_null(^"WorldFx")
var autoplay: Node
var started := false
var vehicle_view: VehicleView
var vehicle_fx: VehicleFx
## S6: HQs, dumps and crates (`match/supply_view.gd`).
var supply_view: Node3D
## S10a: pieces, wire, sites and charges (`match/fort_view.gd`).
var fort_view: Node3D
## S12: wound pips, groundsheets, stretchers, armbands, cots (`match/wound_view.gd`).
var wound_view: Node3D
## S14: flame stream, burning ground and men, strike pose (`match/flame_view.gd`).
var flame_view: Node3D
## Screenshot staging: [seconds before the capture, Callable] still to run.
var _capture_hooks: Array = []


func _ready() -> void:
	vehicle_view = VehicleView.new()
	vehicle_view.name = "Vehicles"
	add_child(vehicle_view)
	vehicle_fx = VehicleFx.new()
	vehicle_fx.name = "VehicleFx"
	add_child(vehicle_fx)
	supply_view = preload("res://match/supply_view.gd").new()
	supply_view.name = "Supply"
	add_child(supply_view)
	fort_view = preload("res://match/fort_view.gd").new()
	fort_view.name = "Fort"
	add_child(fort_view)
	wound_view = preload("res://match/wound_view.gd").new()
	wound_view.name = "Wounds"
	add_child(wound_view)
	flame_view = preload("res://match/flame_view.gd").new()
	flame_view.name = "Flame"
	add_child(flame_view)
	var h: Callable = source.height_at
	camera.height_fn = h
	view.height_fn = h
	view.camera = camera
	view.overlay = $GroundOverlay
	# The camera moves first each frame, so the bridge culls and the HUD
	# projects with this frame's view.
	camera.process_priority = -20
	view.intent.connect(_on_intent)
	if source.has_method("set_fire_preview"):
		view.preview_source = source
	if source.has_method("start_match"):
		if Session.net_mode and source.has_method("attach_net"):
			source.attach_net(Session.net)
		if not source.start_match(Session.match_setup()):
			var err: String = source.get_last_error()
			push_error("Match: could not start the skirmish: %s" % err)
			# Back to the menu, which shows why (S3b: broken mod data).
			Session.start_error = err
			Session.goto_menu.call_deferred()
			return
		var info: Dictionary = source.get_map_info()
		camera.bounds_half_m = float(info.get("half", 512.0))
		var bases: Array = info.get("bases", [])
		var own := int(info.get("own_base", 0))
		if own < bases.size():
			var b: Vector3 = bases[own].pos
			# Look from the own base toward the map centre.
			camera.yaw_deg = rad_to_deg(atan2(b.x, b.z))
			camera.jump_to(b.lerp(Vector3.ZERO, 0.05))
		if world_fx != null:
			world_fx.setup(info, h)
		if Session.net_mode and source.has_method("set_speed"):
			source.set_speed(1.0)
	else:
		if source.has_method("set_minimap_texture"):
			source.set_minimap_texture(ImageTexture.create_from_image(MockMap.make_image(256)))
		camera.bounds_half_m = MockMap.HALF
		camera.jump_to(Vector3(-200, 0, 120))
	started = true
	AudioManager.start_ambient(&"wind")
	if Session.autoplay_scene != "" and source.has_method("start_match"):
		autoplay = AUTOPLAY_SCENE.new()
		autoplay.name = "AutoplayScene"
		add_child(autoplay)
		autoplay.begin(self)
	elif Session.autoplay_enabled() and source.has_method("start_match"):
		autoplay = AUTOPLAY.new()
		autoplay.name = "Autoplay"
		add_child(autoplay)
		autoplay.begin(self)
	var setup := Session.capture_setup()
	if setup.begins_with("net_") and source is MockMatchSource:
		_stage_net(setup)
	elif setup != "" and source is MockMatchSource:
		_stage(setup)
	elif setup == "top":
		# Straight down on point C (checks terrain, woods, flags, rings).
		camera.height = 150.0
		camera.pitch_deg = -89.0
		camera.jump_to(Vector3.ZERO)
	elif setup == "s4_card":
		_stage_s4_card.call_deferred()


## S4 screenshot staging on the real match: the own first line squad
## selected (its member rows on the card) a moment after the start, with
## manpower left so the call-in column shows ready and dimmed tiles.
func _stage_s4_card() -> void:
	await get_tree().create_timer(1.5).timeout
	var own := -1
	for sq in view.state.get("squads", []):
		if int(sq.owner) == view.local_player and String(sq.get("type", "")) == "rifle":
			own = int(sq.id)
			break
	if own != -1:
		view.selection.select_squads(PackedInt32Array([own]))
		var p: Vector3 = view.squads_by_id[own].pos
		camera.height = 45.0
		camera.jump_to(p)


## Debug builds (S3b): re-reads mods/ TOML and restarts this match with the
## same settings. The bridge checks the data first, so a broken file shows
## a banner and the running match goes on (paused, if the menu paused it).
func _reload_data() -> void:
	# The mock source (match_mock.tscn) has no data to reload.
	if not OS.is_debug_build() or Session.net_mode or not source.has_method("check_mods"):
		return
	var err: String = source.check_mods(Session.match_setup())
	if err != "":
		push_warning("Match: data reload refused: %s" % err)
		view.data_error.show_error(err)
		return
	print("Match: reloading mod data and restarting %s" % [Session.match_setup()])
	Session.restart_match()


func _process(_delta: float) -> void:
	if not started:
		return
	if not _capture_hooks.is_empty():
		for hk in _capture_hooks.duplicate():
			if Session.capture_left_s() <= float(hk[0]):
				_capture_hooks.erase(hk)
				hk[1].call()
	var s: Dictionary = source.get_state()
	if s.is_empty():
		return
	if _mock_net():
		_merge_mock_net(s)
	view.update_state(s)
	vehicle_view.update_state(s)
	vehicle_fx.update_state(s)
	supply_view.update_state(s)
	fort_view.update_state(s)
	wound_view.update_state(s)
	flame_view.update_state(s)
	if mock_world != null:
		mock_world.update_state(s)
	if world_fx != null:
		world_fx.update_state(s)
	if autoplay != null:
		autoplay.on_state(s)


func _on_intent(kind: StringName, data: Dictionary) -> void:
	if kind == &"reload_data":
		_reload_data()
		return
	if kind == &"quit_to_menu":
		Session.goto_menu()
		return
	if _mock_net():
		_mock_net_intent(kind, data)
	source.handle_intent(kind, data)


# --- mock net glue (match_mock.tscn with MockNet) -----------------------------

func _mock_net() -> bool:
	return Session.net_mode and Session.is_mock_net()


## What the bridge will put in its own state in net mode: `net`,
## `pending_orders` and the players' names.
func _merge_mock_net(s: Dictionary) -> void:
	var extra: Dictionary = Session.net.match_state()
	s.net = extra.net
	s.pending_orders = extra.pending_orders
	var names: Array = extra.get("player_names", [])
	var players: Array = s.get("players", [])
	for i in mini(names.size(), players.size()):
		if String(names[i]) != "":
			players[i].name = names[i]
			players[i].is_ai = false


func _mock_net_intent(kind: StringName, data: Dictionary) -> void:
	var mock: MockNet = Session.net
	if kind == &"pause":
		mock.mock_pause(data.paused)
		return
	if not MatchView.PENDING_KINDS.has(kind):
		return
	var pos: Variant = data.get("target")
	if pos == null and data.has("polyline") and not data.polyline.is_empty():
		pos = data.polyline[data.polyline.size() / 2]
	if pos is Vector3:
		mock.mock_order(MatchView.PENDING_KINDS[kind], pos)


func _own_ids(type := "") -> PackedInt32Array:
	return source.squad_ids(source.local_player, type)


func _line(pts: Array) -> PackedVector3Array:
	var out := PackedVector3Array()
	for p in pts:
		out.append(Vector3(p.x, source.height_at(p.x, p.y), p.y))
	return out


## Screenshot staging (Session --capture_setup).
func _stage(what: String) -> void:
	match what:
		"hud", "pause", "throw", "rotated", "rotated_45", "north_up", "docked":
			# A firefight in the open south-west of D: four of ours facing
			# three of theirs about 110 m away.
			source.prewarm(60.0)
			var ids := _own_ids()
			var foes: PackedInt32Array = source.squad_ids(1 - source.local_player, "rifle")
			foes.append_array(source.squad_ids(1 - source.local_player, "mg"))
			for i in mini(ids.size(), 4):
				source.place_squad(ids[i], Vector2(120 + i * 32, 300 - i * 14), Vector2(1, -1))
			for i in mini(foes.size(), 3):
				source.place_squad(foes[i], Vector2(205 + i * 30, 205 - i * 12), Vector2(-1, 1))
			source.prewarm(12.0)
			_stage_soldiers(ids)
			camera.height = 76.0
			camera.jump_to(Vector3(176, 0, 276))
			view.update_state(source.get_state())
			source.handle_intent(&"call_in", {"type": "rifle"})
			source.handle_intent(&"call_in", {"type": "mg"})
			if what == "throw":
				# Frag tool armed for the first rifle squad, cursor on the
				# nearest enemy man (in range or not, the screenshot shows it).
				view.selection.select_squads(ids.slice(0, 1))
				view.selection.activate(&"frag")
				var c := _centroid(ids.slice(0, 1))
				view.selection.cursor_override = camera.unproject_position(c + Vector3(16, 0, -16))
			if what == "pause":
				view.pause_menu.open()
			elif what == "rotated" or what == "rotated_45":
				# Minimap turning with the camera (not saved as a setting).
				view.minimap.rotate_with_camera = true
				camera.yaw_deg = 45.0 if what == "rotated_45" else 30.0
				camera.jump_to(Vector3(176, 0, 276))
			elif what == "north_up":
				# Minimap locked north-up (not saved as a setting).
				view.minimap.rotate_with_camera = false
				camera.yaw_deg = 30.0
				camera.jump_to(Vector3(176, 0, 276))
			elif what == "docked":
				view.minimap.dock = "bottom_left"
		"dig":
			var eng := _own_ids("engineer")
			var rifles := _own_ids("rifle")
			var e: Vector3 = _centroid(eng)
			# One rifle squad already digging north of the engineers, and the
			# engineers' trench being laid out with the dig tool.
			source.handle_intent(&"dig", {"squads": rifles.slice(0, 1), "polyline": _line([Vector2(e.x - 10, e.z - 46), Vector2(e.x + 8, e.z - 52), Vector2(e.x + 24, e.z - 50)])})
			source.prewarm(30.0)
			camera.height = 46.0
			camera.pitch_deg = -55.0
			camera.yaw_deg = 0.0
			camera.jump_to(e + Vector3(4, 0, -22))
			view.update_state(source.get_state())
			view.selection.select_squads(eng)
			view.selection.activate(&"dig")
			view.selection.dig_points.append_array(_line([Vector2(e.x - 16, e.z - 20), Vector2(e.x - 2, e.z - 27)]))
			var cur: Vector3 = _line([Vector2(e.x + 14, e.z - 24)])[0]
			view.selection.cursor_override = camera.unproject_position(cur)
		"end":
			source.prewarm(150.0)
			source.force_end(0, "tickets")
		"s3_vehicles", "s3_card", "s3_fit", "s3_locked", "s3_escort":
			_stage_s3(what)
		"s12_wounds":
			# S12: the "hud" firefight; a wounded man bleeding, one
			# bandaged with a leg wound, a downed man, a medic squad and
			# an aid post with a man in a bed; the first rifle squad
			# selected on the aid menu.
			_stage("hud")
			var rifles2 := _own_ids("rifle")
			var at: Vector3 = _centroid(rifles2.slice(0, 1))
			var men: PackedInt32Array = source.unit_ids(rifles2[0])
			source.stage_wound(men[1])
			source.stage_wound(men[2], {"bandaged": true, "legs": true, "treated": false, "bandaging": false}, 48.0)
			source.stage_downed(men[3])
			source.stage_aid_post(at + Vector3(-14, 0, 10))
			var med: int = source.place_medics(Vector2(at.x + 9, at.z + 6))
			source.prewarm(0.1)
			camera.height = 34.0
			camera.jump_to(at)
			view.update_state(source.get_state())
			view.selection.select_squads(PackedInt32Array([rifles2[0], med]))
			view.selection.aid_menu = true
		"s5a_ammo":
			# S5a: the "hud" firefight; the first rifle squad low on rounds
			# and selected (its card rows show each man's rounds), an MG
			# team dry, the second rifle squad holding fire.
			_stage("hud")
			var rifles := _own_ids("rifle")
			var mgs := _own_ids("mg")
			if not rifles.is_empty():
				source.set_rounds(rifles[0], 0.22)
			if not mgs.is_empty():
				source.set_rounds(mgs[0], 0.0)
			if rifles.size() > 1:
				source.handle_intent(&"set_fire", {"units": source.unit_ids(rifles[1]), "mode": "hold"})
			view.update_state(source.get_state())
			view.selection.select_squads(rifles.slice(0, 1))
		"s5b_mortars", "s5b_card":
			_stage_s5b(what)


## S5b screenshot staging on the mock: the "hud" firefight, the own mortar
## 440 m behind the foes (beyond its leader's 400 m) and a rifle squad
## inside its voice link as the observer. "s5b_mortars": the fire-mission
## tool armed, cursor on the first foe squad (Observed, its ring, the link
## line, the knowledge map). "s5b_card": an observed mission on that squad
## ranging in, the mortar selected (card strip and link line).
func _stage_s5b(what: String) -> void:
	_stage("hud")
	var mortars := _own_ids("mortar")
	var rifles := _own_ids("rifle")
	var foes: PackedInt32Array = source.squad_ids(1 - source.local_player, "rifle")
	if mortars.is_empty() or rifles.is_empty() or foes.is_empty():
		return
	var mortar := mortars[0]
	source.place_squad(mortar, Vector2(-60, 560), Vector2(1, -1))
	source.place_squad(rifles[rifles.size() - 1], Vector2(10, 470), Vector2(1, -1))
	var foe: Vector3 = source.squad_pos(foes[0])
	view.update_state(source.get_state())
	camera.height = 330.0
	camera.pitch_deg = -72.0
	camera.jump_to(Vector3(80, 0, 330))
	view.selection.select_squads(PackedInt32Array([mortar]))
	if what == "s5b_mortars":
		view.selection.activate(&"barrage")
		view.selection.cursor_override = camera.unproject_position(foe)
	else:
		source.handle_intent(&"fire_mission", {"squads": PackedInt32Array([mortar]), "target": foe, "rounds": 8})
		source.prewarm(13.0)
		view.update_state(source.get_state())


## S3 screenshot staging on the mock: the "hud" firefight plus four own
## tanks in different states (moving with an escort, bogged, burning,
## repairing), two seen enemy tanks and two wrecks. "s3_card": the first
## tank selected (its card and detail, ammo choice HE). "s3_fit": 4 tanks
## and 8 squads for the 1280x800 roster. "s3_locked": no tanks yet, the
## call-in tile locked with its countdown. "s3_escort": the escort file
## seen close up.
func _stage_s3(what: String) -> void:
	_stage("hud")
	if what == "s3_locked":
		view.selection.select_only(PackedInt32Array())
		return
	var ids := _own_ids()
	if what == "s3_fit":
		source._spawn(source.local_player, "at", Vector2(70, 330))
		source._spawn(source.local_player, "rifle", Vector2(40, 350))
	elif what == "s3_vehicles":
		# An AT team within launcher range of the nearer enemy tank.
		source._spawn(source.local_player, "at", Vector2(176, 268))
		# Time shots into the picture: own tanks fire 0.3 s before it (the
		# hits land: sparks, markers), the enemy and the AT team just before
		# (muzzle flashes, tracers, the rocket trail).
		_capture_hooks = [
			[0.3, func() -> void: source.veh.volley(source.local_player)],
			[0.05, func() -> void:
				source.veh.volley(1 - source.local_player)
				source.at_volley()],
		]
	var tanks: PackedInt32Array = source.stage_vehicles(Vector2(150, 318), Vector2(1, -1), ids[0] if not ids.is_empty() else -1)
	source.prewarm(4.0)
	var s: Dictionary = source.get_state()
	view.update_state(s)
	match what:
		"s3_card", "s3_fit":
			view.selection.select_only(tanks.slice(0, 1))
			view.selection.focus_squad = int(view.vehicles_by_id[tanks[0]].squad)
			view.selection.groups[4] = tanks.duplicate()
		"s3_escort":
			view.selection.select_squads(ids.slice(0, 1))
			var v: Vector3 = source.squad_pos(ids[0])
			camera.height = 38.0
			camera.jump_to(v)
			return
		_:
			view.selection.select_only(tanks.slice(0, 2))
	# Look at the tanks from behind them (south-west), the enemy beyond:
	# the screen centre a little ahead of their centroid.
	var c := Vector3.ZERO
	for id in tanks:
		c += view.unit_pos(id)
	c /= maxi(tanks.size(), 1)
	camera.height = 55.0
	camera.yaw_deg = -45.0
	camera.jump_to(c + Vector3(1, 0, -1).normalized() * 6.0)


## Net screenshot staging (S2) on a MockNet: the "hud" firefight, then the
## net state; "net_pending" adds a move order still in flight.
func _stage_net(what: String) -> void:
	var mock := MockNet.new()
	mock.auto = false
	mock.set_name("Erik")
	Session.net = mock
	Session.net_mode = true
	_stage("hud")
	mock.stage("net_ok" if what == "net_pending" else what)
	if what == "net_pending":
		var ids := _own_ids()
		view.selection.select_squads(ids.slice(0, 1))
		var s0: Dictionary = source.get_state()
		_merge_mock_net(s0)
		view.update_state(s0)
		var c := _centroid(ids.slice(0, 1))
		var g := c + Vector3(-18, 0, -26)
		g.y = source.height_at(g.x, g.z)
		view.selection.order_to_ground(g)
		# Keep the order in flight for the screenshot.
		for p in mock.pending:
			p.exec_at = INF
	var s: Dictionary = source.get_state()
	_merge_mock_net(s)
	view.update_state(s)


## HUD staging for S1b: wounded and pinned men, one man detached and
## sent ahead, two men of the first squad selected and stanced, a group.
func _stage_soldiers(ids: PackedInt32Array) -> void:
	if ids.size() < 3:
		return
	var r1: PackedInt32Array = source.unit_ids(ids[0])
	var r2: PackedInt32Array = source.unit_ids(ids[1])
	var mg: PackedInt32Array = source.unit_ids(ids[2])
	if r1.size() >= 6:
		source.set_soldier(r1[5], 42.0)
	if r2.size() >= 5:
		source.set_soldier(r2[2], 35.0)
		source.set_soldier(r2[3], 80.0, 0.95)
		var ahead: Vector3 = source.soldier_pos(r2[4]) + Vector3(22, 0, -18)
		ahead.y = source.height_at(ahead.x, ahead.z)
		source.handle_intent(&"move_units", {"units": PackedInt32Array([r2[4]]), "target": ahead})
	for i in mini(mg.size(), 2):
		source.set_soldier(mg[i], 90.0, 0.95)
	source.prewarm(2.0)
	view.update_state(source.get_state())
	view.selection.select_squads(ids.slice(0, 3))
	view.selection.groups[1] = view.selection.selected.duplicate()
	view.selection.select_squads(ids.slice(0, 1))
	view.selection.groups[2] = view.selection.selected.duplicate()
	view.selection.set_stance(&"crouch")
	view.selection.groups[3] = source.unit_ids(ids[3])
	if r1.size() >= 6:
		view.selection.select_only(PackedInt32Array([r1[2], r1[5]]))


func _centroid(ids: PackedInt32Array) -> Vector3:
	var c := Vector3.ZERO
	for id in ids:
		c += source.squad_pos(id)
	return c / maxi(ids.size(), 1)
