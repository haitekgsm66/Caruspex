// The look of the car on cloud-diag.de: thin blue light that grows towards the
// edges, fine scan lines and the creases of the panels. Taken from the page of
// the same firm; the light theme needs dark ink instead of added light.
import * as THREE from "three";

const VERTEX = /* glsl */ `
#include <clipping_planes_pars_vertex>
varying vec3 vN;
varying vec3 vV;
void main() {
  vec4 mvPosition = modelViewMatrix * vec4(position, 1.0);
  vN = normalize(normalMatrix * normal);
  vV = normalize(-mvPosition.xyz);
  gl_Position = projectionMatrix * mvPosition;
  #include <clipping_planes_vertex>
}
`;

const FRAGMENT = /* glsl */ `
uniform vec3 uColor;
uniform float uFade;
uniform float uInk;
varying vec3 vN;
varying vec3 vV;
#include <clipping_planes_pars_fragment>
void main() {
  #include <clipping_planes_fragment>
  float f = pow(1.0 - abs(dot(normalize(vN), normalize(vV))), 2.2);
  float lines = 0.03 * step(0.5, fract(gl_FragCoord.y * 0.25));
  float a = 0.025 + f * 0.42 + lines;
  vec3 c = uColor * mix(0.45 + f * 0.75, 1.0, uInk);
  gl_FragColor = vec4(c, a * mix(0.7, 0.55, uInk) * uFade);
}
`;

export function hologramColour(light: boolean): THREE.Color {
  // As in the page: the numbers go to the screen as they are.
  return new THREE.Color().setStyle(light ? "#1c3fa6" : "#3a6bff", THREE.LinearSRGBColorSpace);
}

export function hologramMaterial(light: boolean): THREE.ShaderMaterial {
  return new THREE.ShaderMaterial({
    vertexShader: VERTEX,
    fragmentShader: FRAGMENT,
    transparent: true,
    depthWrite: false,
    clipping: true,
    side: THREE.DoubleSide,
    blending: light ? THREE.NormalBlending : THREE.AdditiveBlending,
    uniforms: { uColor: { value: hologramColour(light) }, uFade: { value: 1 }, uInk: { value: light ? 1 : 0 } },
  });
}

export function hologramLines(light: boolean): THREE.LineBasicMaterial {
  return new THREE.LineBasicMaterial({
    color: light ? "#1c3fa6" : "#5b86ff",
    transparent: true,
    opacity: light ? 0.22 : 0.16,
    blending: light ? THREE.NormalBlending : THREE.AdditiveBlending,
    depthWrite: false,
    toneMapped: false,
  });
}
