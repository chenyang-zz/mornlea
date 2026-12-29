vec3 terrain_near_shade(vec3 texel_rgb, vec4 data, float daylight_level, float sky_light_floor) {
	float level = clamp(daylight_level, 0.0, 1.0);
	float gate = clamp((level - 0.15) / 0.35, 0.0, 1.0);
	float day_t = gate * gate * (3.0 - 2.0 * gate);
	float night_amb = mix(0.3, 1.0, day_t);
	float night_expo = mix(0.5, 1.0, day_t);
	float sky = max(data.y / 15.0, clamp(sky_light_floor, 0.0, 1.0));
	float block = data.z / 15.0;
	float base = max((0.08 + sky * (level - 0.08)) * night_amb, block);
	vec3 linear = pow(texel_rgb, vec3(2.2)) * (data.x * base * night_expo);
	return clamp(
		(linear * (2.51 * linear + 0.03)) / (linear * (2.43 * linear + 0.59) + 0.14),
		vec3(0.0),
		vec3(1.0)
	);
}
