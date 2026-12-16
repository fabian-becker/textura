# Copy into an empty Godot 4 project alongside the foundry/ export. See README.
extends SceneTree

func _init() -> void:
    var material = load("res://foundry/material.tres")
    if not material is ORMMaterial3D or not material.normal_enabled:
        push_error("Could not load ORM material with normal mapping")
        quit(1)
        return
    for property in ["albedo_texture", "normal_texture", "orm_texture"]:
        var tex = material.get(property)
        if not tex is Texture2D or tex.get_width() != 256 or tex.get_height() != 256:
            push_error("Missing or incorrect " + property)
            quit(2)
            return
        print(property, ": ", tex.resource_path)

    var scene = load("res://foundry/textured.glb")
    if not scene is PackedScene:
        push_error("Could not import GLB")
        quit(3)
        return
    var node = scene.instantiate()
    var instances = node.find_children("*", "MeshInstance3D", true, false)
    if node is MeshInstance3D:
        instances.append(node)
    var valid = 0
    for instance in instances:
        for i in instance.mesh.get_surface_count():
            var mat = instance.get_active_material(i)
            if not mat is BaseMaterial3D or not mat.albedo_texture or not mat.normal_enabled or not mat.normal_texture:
                continue
            if mat is StandardMaterial3D and mat.roughness_texture and mat.metallic_texture and mat.ao_enabled and mat.ao_texture:
                valid += 1
            elif mat is ORMMaterial3D and mat.orm_texture:
                valid += 1
    node.free()
    print("Validated textured mesh surfaces: ", valid)
    quit(0 if valid > 0 else 4)
