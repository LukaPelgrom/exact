// Chrome Logo WGSL port: https://vgpu.sh/examples/chrome-logo/source.md
// Source revision and MIT notice: ../landing/vgpu-NOTICE.txt and vgpu-LICENSE.txt.
import { Camera, HalfFloatType, LinearFilter, LinearMipmapLinearFilter, Mesh, NearestFilter, PlaneGeometry, RepeatWrapping, Scene, ShaderMaterial, Texture, WebGLRenderTarget } from 'three';

export async function chromeEnvironment(renderer, signal) {
  const response = await fetch('/assets/landing/studio-small-08.rgbe.png', { signal });
  if (!response.ok) throw new Error('Could not load the chrome environment');
  const bitmap = await createImageBitmap(await response.blob(), { colorSpaceConversion: 'none', premultiplyAlpha: 'none' });
  if (signal.aborted) { bitmap.close(); signal.throwIfAborted(); }
  const packed = new Texture(bitmap);
  packed.flipY = false;
  packed.minFilter = packed.magFilter = NearestFilter;
  packed.generateMipmaps = false;
  packed.needsUpdate = true;
  const target = new WebGLRenderTarget(1024, 512, {
    type: HalfFloatType, minFilter: LinearMipmapLinearFilter, magFilter: LinearFilter,
    wrapS: RepeatWrapping, generateMipmaps: true, depthBuffer: false,
  });
  const geometry = new PlaneGeometry(2, 2);
  const material = new ShaderMaterial({
    toneMapped: false, depthTest: false, depthWrite: false,
    uniforms: { rgbeMap: { value: packed } },
    vertexShader: `
      varying vec2 texcoord;
      void main() { texcoord = uv; gl_Position = vec4(position, 1.0); }
    `,
    fragmentShader: `
      varying vec2 texcoord;
      uniform sampler2D rgbeMap;
      vec3 decode(ivec2 p, ivec2 size) {
        ivec2 q = ivec2((p.x % size.x + size.x) % size.x, clamp(p.y, 0, size.y - 1));
        vec4 rgbe = texelFetch(rgbeMap, q, 0) * 255.0;
        return rgbe.rgb * (rgbe.a > 0.0 ? exp2(rgbe.a - 136.0) : 0.0);
      }
      void main() {
        ivec2 size = textureSize(rgbeMap, 0);
        vec2 position = texcoord * vec2(size) - 0.5;
        ivec2 p = ivec2(floor(position));
        vec2 f = fract(position);
        vec3 top = mix(decode(p, size), decode(p + ivec2(1, 0), size), f.x);
        vec3 bottom = mix(decode(p + ivec2(0, 1), size), decode(p + ivec2(1), size), f.x);
        vec3 radiance = mix(top, bottom, f.y);
        gl_FragColor = vec4(radiance / (1.0 + radiance / 3.0), 1.0);
      }
    `,
  });
  const scene = new Scene();
  scene.add(new Mesh(geometry, material));
  const previous = renderer.getRenderTarget();
  try {
    // Decode RGBE before filtering; compress peak radiance to soften studio fixtures.
    renderer.setRenderTarget(target);
    renderer.render(scene, new Camera());
    return target;
  } catch (error) {
    target.dispose();
    throw error;
  } finally {
    renderer.setRenderTarget(previous);
    packed.dispose(); bitmap.close(); geometry.dispose(); material.dispose();
  }
}

export const chromeShading = `
  uniform sampler2D studio;
  uniform float flowTime;
  uniform vec2 studioTilt;
  varying vec3 objectPosition;
  varying vec3 viewPosition;
  varying vec3 surfaceNormal;

  vec3 studioDirection(vec3 direction) {
    float angle = sin(flowTime * 0.18) * 0.18 + studioTilt.x;
    float c = cos(angle), s = sin(angle);
    vec3 d = vec3(c * direction.x + s * direction.z, direction.y, -s * direction.x + c * direction.z);
    c = cos(-0.22 + studioTilt.y); s = sin(-0.22 + studioTilt.y);
    return normalize(vec3(d.x, c * d.y - s * d.z, s * d.y + c * d.z));
  }

  vec3 environment(vec3 direction, float spread) {
    vec3 d = studioDirection(direction);
    vec2 uv = vec2(atan(d.x, -d.z) / 6.28318530718 + 0.5, acos(clamp(d.y, -1.0, 1.0)) / 3.14159265359);
    float lod = clamp(log2(exp2(6.5) + spread), 0.0, 8.0);
    return textureLod(studio, uv, lod).rgb;
  }

  vec3 shadeChrome(vec3 normal, vec3 view, float spread, vec3 position) {
    vec2 flow = vec2(
      sin(position.x * 9.0 + position.y * 5.0 + flowTime * 0.65)
        + 0.45 * sin(position.y * 15.0 - flowTime * 0.43),
      cos(position.y * 8.0 - position.x * 6.0 + flowTime * 0.52)
        + 0.4 * sin(position.x * 14.0 + flowTime * 0.38)
    );
    // The logo's distance-field face mask becomes a smooth spherical silhouette mask.
    float faceMotion = smoothstep(0.08, 0.55, abs(dot(normal, view)));
    vec3 n = normalize(normal + vec3(flow * 0.035 * faceMotion, 0.0));
    const float k = 0.045;
    vec3 rr = reflect(view, normalize(n * vec3(1.0 + k, 1.0 + k, 1.0)));
    vec3 rg = reflect(view, n);
    vec3 rb = reflect(view, normalize(n * vec3(1.0 - k, 1.0 - k, 1.0)));
    float reflectionSpread = spread + (1.0 - faceMotion) * 1.5;
    vec3 color = vec3(environment(rr, reflectionSpread).r, environment(rg, reflectionSpread).g, environment(rb, reflectionSpread).b);
    float form = smoothstep(-0.2, 0.8, dot(normal, normalize(vec3(-0.45, 0.55, 0.7))));
    color *= mix(0.72, 1.0, form);
    // Rear-facing lights concentrate the sharp reflections at grazing angles.
    vec3 light = studioDirection(rg);
    float key = pow(max(dot(light, normalize(vec3(-0.35, 0.65, -0.68))), 0.0), 12.0);
    float blue = pow(max(dot(light, normalize(vec3(0.72, 0.25, -0.65))), 0.0), 90.0);
    float violet = pow(max(dot(light, normalize(vec3(-0.7, -0.12, -0.7))), 0.0), 65.0);
    float gold = pow(max(dot(light, normalize(vec3(0.3, -0.68, -0.67))), 0.0), 85.0);
    vec3 softboxDirection = normalize(vec3(-0.22, 0.3, -0.93));
    float alignment = max(dot(light, softboxDirection), 0.0);
    float softbox = pow(alignment, 12.0);
    float glint = pow(alignment, 160.0);
    vec3 right = normalize(cross(softboxDirection, vec3(0.0, 1.0, 0.0)));
    vec3 up = cross(softboxDirection, right);
    vec2 uv = vec2(dot(light, right), dot(light, up));
    float rays = (exp(-abs(uv.x) * 16.0 - uv.y * uv.y * 6000.0)
      + exp(-uv.x * uv.x * 6000.0 - abs(uv.y) * 16.0)) * smoothstep(0.93, 0.99, alignment);
    float shimmer = 0.85 + 0.15 * sin(flowTime * 2.2 + position.x * 13.0 + position.y * 9.0);
    float sparkle = (pow(alignment, 720.0) * 0.7 + rays * 0.3) * shimmer;
    color += vec3(0.96, 0.98, 1.0) * key * 1.25
      + vec3(0.98, 0.99, 1.0) * (softbox * 0.65 + glint * 1.6)
      + vec3(0.96, 0.98, 1.0) * sparkle
      + vec3(0.32, 0.58, 1.0) * blue * 2.0
      + vec3(0.72, 0.78, 1.0) * violet * 0.35
      + vec3(1.0, 0.61, 0.24) * gold * 1.35;
    return color * mix(1.08, 0.82, smoothstep(0.6, 1.0, abs(dot(n, view))));
  }

  vec3 chromeColor() {
    vec3 normal = normalize(surfaceNormal);
    vec3 view = normalize(viewPosition);
    vec3 dx = dFdx(normal), dy = dFdy(normal);
    float spread = max(length(dx), length(dy)) * 163.0;
    // Four normals integrate narrow HDR reflections without blurring the whole material.
    vec3 color = shadeChrome(normalize(normal + dx * 0.125 + dy * 0.375), view, spread, objectPosition);
    color += shadeChrome(normalize(normal - dx * 0.375 + dy * 0.125), view, spread, objectPosition);
    color += shadeChrome(normalize(normal - dx * 0.125 - dy * 0.375), view, spread, objectPosition);
    color += shadeChrome(normalize(normal + dx * 0.375 - dy * 0.125), view, spread, objectPosition);
    color *= 0.25 * 1.15;
    vec3 compressed = color / (1.0 + color * 0.18);
    return min(compressed, vec3(0.75))
      + 0.25 * (1.0 - exp(-4.0 * max(compressed - 0.75, vec3(0.0))));
  }
`;
