export function nextLight(light: Light): Light {
  switch (light.kind) {
    case "Red":
      return { kind: "Green" };
    case "Green":
      return { kind: "Amber" };
    case "Amber":
      return { kind: "Red" };
  }
}

export function seconds(light: Light): number {
  return { Red: 30, Green: 25, Amber: 5 }[light.kind];
}

export function lightAfter(light: Light, steps: number): Light {
  let current = light;
  for (let i = 0; i < steps; i++) current = nextLight(current);
  return current;
}

export function totalSeconds(lights: Light[]): number {
  return lights.reduce((sum, light) => sum + seconds(light), 0);
}
