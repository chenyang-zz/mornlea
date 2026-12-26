// Near-field terrain: cutout surface class of the three-way decode split.

shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_always;

#include "res://features/world/terrain_near/shading.gdshaderinc"

// Raw pixel data of the generated atlas; the Rust renderer builds the
// layered texture from assets/generated/atlas.rgba8 and assigns it here,
// because the raw bytes are not a Godot texture resource and Python must
// not embed one.
uniform sampler2DArray atlas : filter_nearest_mipmap, repeat_enable;

// Per-frame daylight in 0..1, defaulting to noon (1.0) where both night
// coefficients are 1.0; the Rust frame driver updates it per frame.
uniform float daylight : hint_range(0.0, 1.0) = 1.0;

varying vec4 terrain_data;

void vertex() {
	terrain_data = CUSTOM0;
}

void fragment() {
	vec4 texel = texture(atlas, vec3(UV, terrain_data.w));
	if (texel.a < 0.5) {
		discard;
	}
	ALBEDO = terrain_near_shade(texel.rgb, terrain_data, daylight);
}
