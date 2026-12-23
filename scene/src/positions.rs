//! Plain translations against an acknowledged native scene (LLP 1172.023.000 R6).
use crate::*;

const TRANSFORM: u64 = Header::table_bit(Table::Transform as u32);

impl Producer {
    /// A changed run or a held overlay requires ordinary projection.
    pub fn publish_positions(
        &mut self,
        base: &mut Tables,
        first: u32,
        old: &[[f32; 2]],
        next: &[[f32; 2]],
    ) -> Refused<Option<Revision>> {
        if !self.based() || self.acknowledged_tables().is_some() || old.len() != next.len() {
            return Ok(None);
        }
        let mut made = super::producer::effect_revision(
            &self.walked,
            self.acknowledged_revision(),
            self.revision,
        )?;
        made.header.tables = TRANSFORM;
        made.positions = next
            .iter()
            .zip(old)
            .enumerate()
            .filter_map(|(i, (&[tx, ty], previous))| {
                ([tx, ty] != *previous).then(|| Position::new(first + i as u32, tx, ty))
            })
            .collect();
        if made.positions.is_empty() {
            return Ok(None);
        }
        self.walked.apply(&made)?;
        base.sides.move_views(&made.positions);
        self.revision = made.header.revision;
        self.out = Some((self.revision, None, None));
        Ok(Some(made))
    }
}

impl Snapshot {
    pub(super) fn apply_positions(&mut self, r: &Revision) -> Refusal {
        if r.header.whole != 0
            || r.header.tables != TRANSFORM
            || r.header.roots as usize != self.roots.len()
            || r.children != self.roots
            || r.size()
                != size_of::<Header>()
                    + size_of_val(r.children.as_slice())
                    + size_of_val(r.positions.as_slice())
        {
            return Err("send positions alone against the held roots".into());
        }
        let mut previous = 0;
        for p in &r.positions {
            if p.node <= previous
                || !p.tx.is_finite()
                || !p.ty.is_finite()
                || self.item(p.node).is_none()
            {
                return Err("send finite translations in increasing mounted node order".into());
            }
            previous = p.node;
        }
        self.sides.move_views(&r.positions);
        self.header = r.header;
        Ok(())
    }
}

impl Position {
    fn install(self, rows: &mut Rows<Transform>) {
        if self.tx == 0. && self.ty == 0. {
            rows.remove(&self.node.into());
        } else {
            rows.insert(self.node.into(), (self.transform(), String::new()));
        }
    }
    fn transform(self) -> Transform {
        Transform {
            node: self.node,
            tx: self.tx,
            ty: self.ty,
            scale: 1.,
            axis_z: 1.,
            ..Default::default()
        }
    }
}

impl Sides {
    fn move_views(&mut self, positions: &[Position]) {
        let rows = &mut self.transforms;
        let mut membership = Vec::new();
        if positions.len() * 4 < rows.len() {
            for &p in positions {
                p.install(rows);
            }
            return;
        }
        // Change the key set only after the cursor is gone. Identity is absent.
        let mut cursor = rows.iter_mut().peekable();
        for &p in positions {
            let key = u64::from(p.node);
            while cursor.peek().is_some_and(|(k, _)| **k < key) {
                cursor.next();
            }
            if p.tx != 0. || p.ty != 0. {
                if let Some((_, (row, _))) = cursor.next_if(|(k, _)| **k == key) {
                    *row = p.transform();
                    continue;
                }
            }
            membership.push(p);
        }
        for p in membership {
            p.install(rows);
        }
    }
}

impl Snapshot {
    /// The projection must already agree with the materialized field value.
    pub fn plain_leaf(&self, node: u32, host: Host, [tx, ty]: [f32; 2]) -> bool {
        self.item(node).is_some_and(|i| i.node.kind == Kind::Box as u32 && i.children.is_empty())
            && self.row::<Transform>(node).map_or(tx == 0. && ty == 0., |(t, _)| {
                *t == Position::new(node, tx, ty).transform()
            })
            && self.tier(node, host) == Some(Tier::View)
            && self.row::<BoxShadow>(node).is_none()
            && self.row::<PressFeedback>(node).is_none()
            && self.row::<KeyframeAnim>(node).is_none()
            && self.row::<ClipRect>(node).is_none()
    }
}
