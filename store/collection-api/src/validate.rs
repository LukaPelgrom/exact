use crate::ordered::Set;
use crate::*;

macro_rules! port {
    ($tag:literal $name:ident, |$record:pat_param, $schema:pat_param| $check:expr) => {
        impl Record for $name {
            const TAG: u8 = $tag;
            fn validate(&self, schema: &Descriptor<'_>) -> Result<(), Invalid> {
                let ($record, $schema) = (self, schema);
                $check
            }
        }
    };
}

port!(1 Batch, |batch, schema| {
    require(
        schema.sources.iter().any(|source| source.id == batch.source),
        Invalid::Source,
    )?;
    for delta in &batch.deltas {
        schema.bound(batch.source, delta.collection)?;
        delta.validate(schema)?;
        require(
            !matches!(&delta.edit, DeltaEdit::Replace(page) if page.ticket.source != batch.source),
            Invalid::Page,
        )?;
    }
    Ok(())
});
port!(2 Delta, |delta, schema| {
    let collection = schema.collection(delta.collection)?;
    match &delta.edit {
        DeltaEdit::Put(row) => collection.validate_row(row),
        DeltaEdit::Remove(key) => collection.validate_key(key),
        DeltaEdit::Mark(mark) => collection.span(&mark.span),
        DeltaEdit::Replace(page) => validate_page(schema, collection, page),
    }
});

fn validate_page(
    schema: &Descriptor<'_>,
    collection: &Collection<'_>,
    page: &Page,
) -> Result<(), Invalid> {
    let ticket = &page.ticket;
    require(ticket.collection == collection.id, Invalid::Page)?;
    schema.bound(ticket.source, ticket.collection)?;
    let (lo, hi) = collection.span_keys(&ticket.span)?;
    let mut supplied = Set::new();
    for row in &page.rows {
        let position = collection.position(row)?;
        require(
            position.order.starts_with(&ticket.span.prefix),
            Invalid::Page,
        )?;
        let bytes = collection.position_key(&position)?;
        require(lo <= bytes && bytes < hi, Invalid::Page)?;
        require(supplied.add(collection.key(&position.key)?), Invalid::Page)?;
    }
    Ok(())
}
port!(3 Ticket, |ticket, schema| schema.bound(ticket.source, ticket.collection)?.span(&ticket.span));
port!(4 Anchor, |anchor, schema| match anchor {
    Anchor::Start | Anchor::End => Ok(()),
    Anchor::At(at) => located(at, schema.collection(at.identity.collection)?, &[]),
});
port!(5 Demand, |demand, schema| {
    let collection = schema.collection(demand.collection)?;
    collection.prefix_key_len(&demand.prefix)?;
    match &demand.anchor {
        Anchor::Start | Anchor::End => Ok(()),
        Anchor::At(at) => located(at, collection, &demand.prefix),
    }
});
port!(6 Ack, |_, _| Ok(()));
port!(7 Refusal, |_, _| Ok(()));
port!(8 Receipt, |receipt, schema| {
    let collection = schema.collection(receipt.collection)?;
    let prefix = &receipt.prefix;
    collection.validate_cut(prefix, &receipt.low.cut)?;
    collection.validate_cut(prefix, &receipt.high.cut)?;
    if let Some(at) = &receipt.anchor { located(at, collection, prefix)?; }
    let presented = |row: &Presented| {
        located(&row.at, collection, prefix)?;
        if !collection.row_matches_position(&row.row, &row.at.position)? { return Err(Invalid::Projection); }
        Ok(())
    };
    match &receipt.changes {
        Changes::Reset(rows) => rows.iter().try_for_each(presented),
        Changes::Edit(edits) => edits.iter().try_for_each(|edit| match edit {
            Edit::Insert(Insert { row, index: _ }) | Edit::Update(Update { row, index: _ }) => presented(row),
            Edit::Delete(delete) => identity(&delete.identity, collection),
            Edit::Move(movement) => located(&movement.at, collection, prefix),
        }),
    }
});
port!(9 Resume, |_, _| Ok(()));
port!(10 ApplyReply, |_, _| Ok(()));

fn identity(id: &Identity, collection: &Collection<'_>) -> Result<(), Invalid> {
    require(id.collection == collection.id, Invalid::Collection)?;
    collection.validate_key(&id.key)
}

fn located(at: &Located, collection: &Collection<'_>, prefix: &[Value]) -> Result<(), Invalid> {
    require(at.identity.collection == collection.id, Invalid::Collection)?;
    require(
        at.position.order.starts_with(prefix) && at.identity.key == at.position.key,
        Invalid::Projection,
    )?;
    collection.validate_position(&at.position)
}
