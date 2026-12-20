import { PerspectiveCamera, Scene, Vector3, WebGLRenderer } from 'three';
import { pearl } from './pearl.mjs';
import { gridTrace, gridRevealDuration } from './grid-trace.mjs';

class LandingArt {
  constructor(element) {
    this.element = element;
    this.document = element.ownerDocument;
    this.window = this.document.defaultView;
    this.listeners = new AbortController();
    this.canvas = this.document.createElement('canvas');
    this.canvas.setAttribute('aria-hidden', 'true');
    this.canvas.style.cssText = 'display:none;width:100%;height:100%;pointer-events:none;opacity:1';
    this.canvas.hidden = true;
    element.append(this.canvas);
    this.motion = this.window.matchMedia('(prefers-reduced-motion: reduce)');
    this.reducedMotion = this.motion.matches;
    this.rotation = { x: 0, y: 0 };
    this.target = { x: 0, y: 0 };
    this.setInteractive(false);
    this.elapsed = 0;
    this.idleAngle = 0;
    this.idleAxis = new Vector3(0.45, 0.75, 0.25).normalize();
    this.frame = 0;
    this.visible = false;
    this.width = this.height = 0;
    this.tick = time => this.draw(time);
    const options = { signal: this.listeners.signal };
    this.motion.addEventListener('change', () => {
      this.reducedMotion = this.motion.matches;
      this.elapsed = 0;
      this.idleAngle = 0;
      this.update();
    }, options);
    this.document.addEventListener('visibilitychange', () => {
      this.update();
    }, options);
    this.window.addEventListener('resize', () => { this.resize(); this.update(); }, options);
    this.element.addEventListener('pointermove', event => {
      if (!this.interactive || event.pointerType !== 'mouse') return;
      const box = this.element.getBoundingClientRect();
      this.target.x = ((event.clientY - box.top) / box.height - 0.5) * 0.88;
      this.target.y = ((event.clientX - box.left) / box.width - 0.5) * 0.88;
      if (this.reducedMotion) this.update();
    }, options);
    this.element.addEventListener('pointerleave', event => {
      if (event.pointerType !== 'mouse') return;
      this.target.x = this.target.y = 0;
      if (this.reducedMotion) this.update();
    }, options);
    this.element.addEventListener('keydown', event => {
      if (!this.interactive || event.altKey || event.ctrlKey || event.metaKey) return;
      if (event.key === 'Escape') {
        this.target.x = this.target.y = 0;
        this.update();
        return;
      }
      const directions = { ArrowLeft: [0, -0.15], ArrowRight: [0, 0.15], ArrowUp: [-0.15, 0], ArrowDown: [0.15, 0] };
      const direction = directions[event.key];
      if (!direction) return;
      this.target.x = Math.max(-0.45, Math.min(0.45, this.target.x + direction[0]));
      this.target.y = Math.max(-0.45, Math.min(0.45, this.target.y + direction[1]));
      this.update();
      event.preventDefault();
    }, options);
    this.canvas.addEventListener('webglcontextlost', event => {
      event.preventDefault();
      this.failed = true;
      this.release();
    }, options);
    this.canvas.addEventListener('webglcontextrestored', () => {
      this.failed = false;
      this.update();
    }, options);
    this.sizeObserver = new ResizeObserver(([entry]) => {
      this.width = entry.contentRect.width;
      this.height = entry.contentRect.height;
      this.resize();
      this.update();
    });
    this.sizeObserver.observe(element);
    this.intersection = new IntersectionObserver(([entry]) => {
      this.visible = entry.isIntersecting;
      this.update();
    });
    this.intersection.observe(element);
    const gridImage = this.document.getElementById('landing-grid');
    if (gridImage) {
      gridTrace(gridImage, this.listeners.signal).then(trace => {
        if (this.destroyed) { trace.dispose(); return; }
        this.grid = trace;
        this.grid.update(this.elapsed, this.reducedMotion || this.failed);
        this.update();
      }).catch(() => {});
    }
    this.update();
  }

  setInteractive(enabled) {
    if (this.interactive === enabled) return;
    this.interactive = enabled;
    this.element.inert = !enabled;
    if (!enabled) this.target.x = this.target.y = 0;
  }

  update() {
    this.stop();
    this.grid?.update(this.elapsed, this.reducedMotion || this.failed);
    if (this.destroyed || this.failed || !this.visible || this.document.hidden || !this.width || !this.height) return;
    if (!this.renderer) this.initialize();
    if (!this.renderer) { this.grid?.update(this.elapsed, true); return; }
    if (!this.pearl.ready) return;
    this.render();
    if (!this.warmed) {
      this.warmed = true;
      this.renderer.compileAsync(this.scene, this.camera).catch(() => {});
    }
    if (!this.reducedMotion) this.frame = this.window.requestAnimationFrame(this.tick);
  }

  initialize() {
    const context = this.canvas.getContext('webgl2', { alpha: true, antialias: true, powerPreference: 'low-power' });
    if (!context) { this.failed = true; return; }
    try {
      this.renderer = new WebGLRenderer({ canvas: this.canvas, context, alpha: true, antialias: true });
      this.renderer.setClearColor(0, 0);
      this.scene = new Scene();
      this.camera = new PerspectiveCamera(40, 522 / 524.411, 1, 2000);
      this.camera.position.z = 760;
      this.pearl = pearl(this.renderer, () => this.update(), () => {
        this.failed = true;
        this.release();
      });
      this.warmed = false;
      // Center the sphere between the grid's inner straight guides.
      this.pearl.group.position.set(0.574, -0.574, 0);
      this.scene.add(this.pearl.group);
      this.resize();
    } catch {
      this.failed = true;
      this.release();
    }
  }

  resize() {
    if (!this.renderer || !this.width || !this.height) return;
    const ratio = Math.min(this.window.devicePixelRatio || 1, 2);
    this.renderer.setPixelRatio(ratio);
    this.renderer.setSize(this.width, this.height, false);
    this.camera.aspect = this.width / this.height;
    this.camera.updateProjectionMatrix();
  }

  render() {
    const { group, duration } = this.pearl;
    const still = this.reducedMotion;
    this.grid?.update(this.elapsed, still);
    group.visible = still || this.elapsed >= gridRevealDuration;
    const appearance = still ? duration : Math.max(0, this.elapsed - gridRevealDuration);
    const follow = still ? 1 : 0.18;
    this.rotation.x += (this.target.x - this.rotation.x) * follow;
    this.rotation.y += (this.target.y - this.rotation.y) * follow;
    this.pearl.update(appearance, this.rotation);
    group.rotation.set(this.rotation.x, this.rotation.y, 0);
    group.rotateOnWorldAxis(this.idleAxis, still ? 0 : this.idleAngle);
    this.renderer.render(this.scene, this.camera);
    this.canvas.hidden = false;
    this.canvas.style.display = 'block';
    this.setInteractive(group.visible);
  }

  draw(time) {
    this.frame = 0;
    if (!this.renderer || this.destroyed) return;
    const delta = this.lastTime === undefined ? 0 : Math.max(0, time - this.lastTime);
    this.lastTime = time;
    this.elapsed += delta / 1000;
    const entrance = Math.max(0, Math.min((this.elapsed - gridRevealDuration - this.pearl.duration) / this.pearl.rotationDuration, 1));
    const spin = entrance * entrance * (3 - 2 * entrance);
    this.idleAngle += delta / 1000 * 0.22 * spin;
    this.render();
    this.frame = this.window.requestAnimationFrame(this.tick);
  }

  stop() {
    if (this.frame) this.window.cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.lastTime = undefined;
  }

  release() {
    this.stop();
    this.grid?.update(this.elapsed, true);
    this.setInteractive(false);
    this.canvas.hidden = true;
    this.canvas.style.display = 'none';
    this.pearl?.dispose();
    this.renderer?.dispose();
    this.pearl = this.renderer = this.scene = null;
  }

  destroy() {
    if (this.destroyed) return;
    this.destroyed = true;
    this.listeners.abort();
    this.grid?.dispose();
    this.grid = null;
    this.sizeObserver.disconnect();
    this.intersection.disconnect();
    const renderer = this.renderer;
    this.release();
    renderer?.forceContextLoss();
    this.canvas.remove();
  }
}

const element = document.getElementById('landing-art');
if (element) {
  let artwork = new LandingArt(element);
  window.addEventListener('pagehide', () => {
    artwork?.destroy();
    artwork = null;
  });
  window.addEventListener('pageshow', event => {
    if (event.persisted && !artwork) artwork = new LandingArt(element);
  });
}
