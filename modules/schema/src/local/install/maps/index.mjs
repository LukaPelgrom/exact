import maplibre from 'maplibre-gl';
import css from 'maplibre-gl/dist/maplibre-gl.css' with { type: 'text' };

function position({ latitude, longitude }) {
  if (Math.abs(latitude) > 90 || Math.abs(longitude) > 180) {
    throw Error('MapCoordinate needs latitude in [-90,90] and longitude in [-180,180]');
  }
  return [longitude, latitude];
}

function same(a, b) {
  return a?.[0] === b[0] && a[1] === b[1];
}

function keyed(items) {
  const result = new Map();
  for (const item of items) {
    if (!item.id.trim() || result.has(item.id)) throw Error('Give each map item a unique id');
    result.set(item.id, item);
  }
  return result;
}

function overlay(item) {
  if (!item.id.trim()) throw Error('Give each overlay a nonempty id');
  const polygon = 'fillColor' in item;
  const points = item.coordinates.map(position);
  if (new Set(points.map(String)).size < (polygon ? 3 : 2)) {
    throw Error(polygon ? 'Give MapPolygon three distinct points' : 'Give MapPolyline two distinct points');
  }
  if (polygon && !same(points.at(-1), points[0])) points.push(points[0]);
  const hex = /^#[0-9a-f]{6}([0-9a-f]{2})?$/i;
  if (!hex.test(item.color) || (polygon && !hex.test(item.fillColor)) || item.width <= 0) {
    throw Error('Use #rrggbb or #rrggbbaa colors and a positive stroke width');
  }
  const geometry = polygon
    ? { type: 'Polygon', coordinates: [points] }
    : { type: 'LineString', coordinates: points };
  const id = 'exact-' + geometry.type + '-' + item.id;
  const layers = [];
  if (polygon) {
    layers.push({
      id: 'fill-' + id, type: 'fill', source: id,
      paint: { 'fill-color': item.fillColor },
    });
  }
  layers.push({
    id, type: 'line', source: id,
    paint: { 'line-color': item.color, 'line-width': item.width },
  });
  return { id, layers, points, data: { type: 'Feature', properties: {}, geometry } };
}

class MapView {
  constructor({ element, props, events }) {
    this.events = events;
    this.markers = new Map();
    this.host = element.ownerDocument.createElement('div');
    this.host.style.height = '100%';
    element.append(this.host);
    const root = this.host.attachShadow({ mode: 'open' });
    const style = element.ownerDocument.createElement('style');
    style.textContent = css;
    const container = element.ownerDocument.createElement('div');
    container.style.height = '100%';
    root.append(style, container);
    try {
      this.map = new maplibre.Map({ container });
      this.map.on('error', () => {
        if (this.styleState !== 'loading') return;
        this.styleState = 'failed';
        events.emit('unavailable', 'Check the map style URL and access to its resources');
      });
      this.map.on('style.load', () => {
        this.styleState = 'ready';
        this.draw();
      });
      this.setProps(props);
    } catch (error) {
      this.destroy();
      throw error;
    }
  }

  setProps({ styleUrl, center, zoomLevel, polygons = [], polylines = [], markers = [] }) {
    let next, pins, overlays;
    try {
      if (!styleUrl.trim()) throw Error('Set styleUrl to a MapLibre style URL');
      if (zoomLevel < -2 || zoomLevel > 22) throw Error('Set zoomLevel between -2 and 22');
      next = position(center);
      pins = keyed(markers.map(item => ({ ...item, point: position(item.coordinate) })));
      const ordered = [...polygons, ...polylines].sort((a, b) => a.zIndex - b.zIndex);
      overlays = keyed(ordered.map(overlay));
    } catch (error) {
      // Throwing retires the view. Only the first mount has no valid map to keep.
      if (!this.styleUrl) throw error;
      this.events.emit('unavailable', error.message);
      return;
    }
    if (this.styleUrl !== styleUrl) {
      this.map.setStyle(styleUrl, { diff: false });
      this.styleUrl = styleUrl;
      this.styleState = 'loading';
      this.drawn = new Map();
    }
    const camera = {};
    if (!same(this.center, next)) camera.center = next;
    if (this.zoom !== zoomLevel) camera.zoom = zoomLevel;
    if (Object.keys(camera).length) this.map.jumpTo(camera);
    this.center = next;
    this.zoom = zoomLevel;
    this.overlays = overlays;
    if (this.styleState === 'ready') this.draw();
    this.setMarkers(pins);
  }

  setMarkers(pins) {
    for (const [id, pin] of this.markers) {
      if (!pins.has(id)) {
        pin.getElement().onclick = null;
        pin.remove();
        this.markers.delete(id);
      }
    }
    for (const [id, { point, label }] of pins) {
      let pin = this.markers.get(id);
      if (!pin) {
        const button = this.host.ownerDocument.createElement('button');
        button.type = 'button';
        button.onclick = () => this.events.emit('markerpress', id);
        pin = new maplibre.Marker({ element: button }).setLngLat(point).addTo(this.map);
        this.markers.set(id, pin);
      } else if (!same(pin.getLngLat().toArray(), point)) pin.setLngLat(point);
      const button = pin.getElement();
      const title = label.trim() || id;
      if (button.textContent !== title) {
        button.textContent = title;
        button.setAttribute('aria-label', title);
      }
    }
  }

  draw() {
    const map = this.map;
    for (const [id, old] of this.drawn) {
      if (this.overlays.has(id)) continue;
      for (const layer of old.layers) map.removeLayer(layer.id);
      map.removeSource(id);
      this.drawn.delete(id);
    }
    // New layers go on top. Once the orders diverge, append the remaining
    // retained layers in paint order too, keeping each fill under its stroke.
    const order = this.drawn.keys();
    let reorder = false;
    for (const [id, { data, layers, points }] of this.overlays) {
      const old = this.drawn.get(id);
      reorder ||= order.next().value !== id;
      if (!old) {
        map.addSource(id, { type: 'geojson', data });
        for (const layer of layers) map.addLayer(layer);
      } else {
        if (points.length !== old.points.length || points.some((p, i) => !same(p, old.points[i]))) {
          map.getSource(id).setData(data);
        }
        for (const [index, layer] of layers.entries()) {
          for (const [key, value] of Object.entries(layer.paint)) {
            if (value !== old.layers[index].paint[key]) map.setPaintProperty(layer.id, key, value);
          }
        }
        if (reorder) for (const layer of layers) map.moveLayer(layer.id);
      }
    }
    this.drawn = this.overlays;
  }

  destroy() {
    this.setMarkers(new Map());
    this.map?.remove();
    this.host.remove();
  }
}

export const roster = { 'map-view': { view: MapView } };
