import { Group, Mesh, ShaderMaterial, SphereGeometry, Vector2 } from 'three';
import { chromeEnvironment, chromeShading } from './vgpu-chrome.mjs';

export function pearl(renderer, onReady, onError) {
  const duration = 0.65, rotationDuration = 0.3;
  const loading = new AbortController();
  let environment, ready = false;
  // Its perspective silhouette spans the inner guides, 195.708 of the grid's 522 units.
  const geometry = new SphereGeometry(102.29, 96, 64);
  const uniforms = {
    studio: { value: null },
    studioTilt: { value: new Vector2() },
    flowTime: { value: 0 },
    opacity: { value: 0 },
  };
  const material = new ShaderMaterial({
    transparent: true, toneMapped: false, uniforms,
    vertexShader: `
      varying vec3 objectPosition;
      varying vec3 viewPosition;
      varying vec3 surfaceNormal;
      void main() {
        objectPosition = normalize(position) * 0.5;
        surfaceNormal = normalMatrix * normal;
        vec4 p = modelViewMatrix * vec4(position, 1.0);
        viewPosition = p.xyz;
        gl_Position = projectionMatrix * p;
      }
    `,
    fragmentShader: `
      ${chromeShading}
      uniform float opacity;
      void main() {
        vec2 uv = normalize(surfaceNormal).xy * vec2(0.5, -0.5) + 0.5;
        float ripple = sin(uv.x * 12.0 + uv.y * 7.0) * 0.045
          + sin(uv.x * 25.0 - uv.y * 11.0) * 0.025;
        float front = opacity * 1.6 - 0.3;
        float diagonal = (uv.x + uv.y) * 0.5;
        float revealed = smoothstep(diagonal + ripple - 0.22, diagonal + ripple + 0.22, front);
        gl_FragColor = vec4(chromeColor(), opacity * revealed);
      }
    `,
  });
  const sphere = new Mesh(geometry, material);
  const group = new Group();
  group.add(sphere);
  chromeEnvironment(renderer, loading.signal).then(target => {
    if (loading.signal.aborted) { target.dispose(); return; }
    environment = target;
    uniforms.studio.value = target.texture;
    ready = true;
    onReady();
  }).catch(error => { if (!loading.signal.aborted) onError(error); });
  return {
    group, duration, rotationDuration,
    get ready() { return ready; },
    update(time, tilt) {
      uniforms.studioTilt.value.set(tilt.y, tilt.x);
      const appearance = Math.max(0, Math.min(1, time / duration));
      const appeared = appearance * appearance * (3 - 2 * appearance);
      sphere.scale.setScalar(0.88 + appeared * 0.12);
      uniforms.opacity.value = appeared;
      uniforms.flowTime.value = Math.max(0, time - duration);
    },
    dispose() {
      loading.abort();
      geometry.dispose(); material.dispose(); environment?.dispose();
    },
  };
}
