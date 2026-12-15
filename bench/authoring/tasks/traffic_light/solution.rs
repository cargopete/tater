pub fn next_light(light: Light) -> Light {
    match light {
        Light::Red => Light::Green,
        Light::Green => Light::Amber,
        Light::Amber => Light::Red,
    }
}

pub fn seconds(light: Light) -> i64 {
    match light {
        Light::Red => 30,
        Light::Green => 25,
        Light::Amber => 5,
    }
}

pub fn light_after(light: Light, steps: i64) -> Light {
    (0..steps).fold(light, |light, _| next_light(light))
}

pub fn total_seconds(lights: Vec<Light>) -> i64 {
    lights.into_iter().map(seconds).sum()
}
