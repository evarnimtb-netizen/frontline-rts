class_name RenderBounds
extends RefCounted
## Culling boxes for the MultiMesh and ImmediateMesh layers: their instances
## move every frame, so Godot's own bound would be stale. Both cover the
## largest map (1536 m) with room to spare.

## Pools of effects and vehicle parts (a map and some air above it).
const WIDE := AABB(Vector3(-2048, -256, -2048), Vector3(4096, 1024, 4096))
## The ground overlays and selection rings, which also draw past the edge.
const HUGE := AABB(Vector3(-4096, -512, -4096), Vector3(8192, 1024, 8192))
