use std::collections::BTreeMap;

type Frames = BTreeMap<String, [f64; 4]>;

impl crate::Tables {
    /// Project layout and transformed frames in scene order. The engine supplies the
    /// live slot, parent, authored name and scroll travel for each mounted node.
    pub fn action_frames<K: Copy + Ord>(
        &self,
        mut read: impl FnMut(&crate::Node) -> Option<(K, Option<K>, Option<String>, [f64; 2])>,
    ) -> (Frames, Frames) {
        let mut origins = BTreeMap::new();
        let mut placements = BTreeMap::new();
        let mut layout = Frames::new();
        let mut transformed = Frames::new();
        for node in self.items.iter().map(|item| &item.node) {
            let Some((key, parent, name, [across, down])) = read(node) else { continue };
            let [px, py] = parent.and_then(|p| origins.get(&p).copied()).unwrap_or_default();
            let [dx, dy, width, height] = [node.x, node.y, node.width, node.height].map(f64::from);
            let (x, y) = (px + dx, py + dy);
            let ancestor = parent.and_then(|p| placements.get(&p).copied());
            let placement = self.sides.placement(ancestor, node, [x, y]);
            if let Some(id) = name.filter(|id| !id.is_empty()) {
                let rect = [x, y, width, height];
                match placement.map(|map| map.frame(width, height)) {
                    Some(bounds) if bounds != rect => {
                        transformed.insert(id.clone(), bounds);
                    }
                    _ => {
                        transformed.remove(&id);
                    }
                }
                layout.insert(id, rect);
            }
            // Only descendants travel with the document, in the port's own axes.
            origins.insert(key, [x - across, y - down]);
            if let Some(mut map) = placement {
                map.shift(-across, -down);
                placements.insert(key, map);
            }
        }
        (layout, transformed)
    }
}

/// Keep the local axes until the reader asks for a bounding box. Taking
/// bounds at each ancestor would inflate a child under opposite rotations.
#[derive(Clone, Copy)]
pub struct Placement {
    origin: [f64; 2],
    axes: [f64; 4],
}

impl Placement {
    #[cfg(exact_native)]
    fn at(x: f64, y: f64) -> Self {
        Self { origin: [x, y], axes: [1., 0., 0., 1.] }
    }

    fn vector(&self, x: f64, y: f64) -> [f64; 2] {
        let [a, b, c, d] = self.axes;
        [a * x + c * y, b * x + d * y]
    }

    pub fn shift(&mut self, x: f64, y: f64) {
        let [dx, dy] = self.vector(x, y);
        self.origin[0] += dx;
        self.origin[1] += dy;
    }

    #[cfg(exact_native)]
    fn transform(&mut self, row: &crate::Transform, width: f64, height: f64) {
        let tx = f64::from(row.tx) + f64::from(row.tx_pct) * 0.01 * width;
        let ty = f64::from(row.ty) + f64::from(row.ty_pct) * 0.01 * height;
        self.shift(tx, ty);
        if row.angle == 0. && row.scale == 1. {
            return;
        }
        // The published translation already includes any noncentral scale pivot.
        let half = self.vector(width / 2., height / 2.);
        let scale = f64::from(row.scale);
        if row.angle != 0. {
            // Project the axis rotation onto the layer plane.
            let axis = [row.axis_x, row.axis_y, row.axis_z].map(f64::from);
            let length = axis.iter().map(|n| n * n).sum::<f64>().sqrt();
            let [x, y, z] = axis.map(|n| n / length);
            let (sin, cos) = (f64::from(row.angle) % 360.).to_radians().sin_cos();
            let k = 1. - cos;
            let [a, b] = self.vector(cos + k * x * x, k * x * y + sin * z);
            let [c, d] = self.vector(k * x * y - sin * z, cos + k * y * y);
            self.axes = [a, b, c, d];
        }
        self.axes = self.axes.map(|n| scale * n);
        let next = self.vector(width / 2., height / 2.);
        self.origin[0] += half[0] - next[0];
        self.origin[1] += half[1] - next[1];
    }

    pub fn frame(&self, width: f64, height: f64) -> [f64; 4] {
        let [a, b, c, d] = self.axes;
        let (ax, ay) = (a * width, b * width);
        let (bx, by) = (c * height, d * height);
        [
            self.origin[0] + ax.min(0.) + bx.min(0.),
            self.origin[1] + ay.min(0.) + by.min(0.),
            ax.abs() + bx.abs(),
            ay.abs() + by.abs(),
        ]
    }
}

impl crate::Sides {
    /// Compose a mounted node with its parent's transformed axes. The caller
    /// supplies the layout origin, including scroll travel up to this node.
    pub fn placement(
        &self,
        mut placement: Option<Placement>,
        node: &crate::Node,
        [x, y]: [f64; 2],
    ) -> Option<Placement> {
        let [dx, dy] = [node.x, node.y].map(f64::from);
        #[cfg(exact_native)]
        let [width, height] = [node.width, node.height].map(f64::from);
        #[cfg(not(exact_native))]
        let _ = (x, y);

        if let Some(map) = &mut placement {
            map.shift(dx, dy);
        }
        #[cfg(exact_native)]
        if let Some((transform, _)) = self.transforms.get(&u64::from(node.node)) {
            // A row can carry just the transition policy.
            if transform.scale != 1.
                || transform.angle != 0.
                || [transform.tx, transform.ty, transform.tx_pct, transform.ty_pct] != [0.; 4]
            {
                placement
                    .get_or_insert_with(|| Placement::at(x, y))
                    .transform(transform, width, height);
            }
        }
        placement
    }
}
