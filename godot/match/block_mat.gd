class_name BlockMat
extends RefCounted
## The plain box material of the blockout renderers (FortView, SupplyView):
## one StandardMaterial3D per colour and alpha, kept in the caller's cache.


## The cached material for `col` at `alpha`; made on first use. The key is an
## int (RGBA8 plus alpha in percent), so a frame's lookups allocate nothing.
static func get_mat(cache: Dictionary, col: Color, alpha: float) -> StandardMaterial3D:
	var key := (col.to_rgba32() << 8) | clampi(roundi(alpha * 100.0), 0, 100)
	if cache.has(key):
		return cache[key]
	var m := StandardMaterial3D.new()
	m.albedo_color = Color(col, alpha)
	m.roughness = 0.9
	if alpha < 1.0:
		m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	cache[key] = m
	return m
