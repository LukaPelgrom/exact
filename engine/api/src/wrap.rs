// Drawing and collection engines change the capability while forwarding the same request.
fn wrap_work<C, D>(mut wrap: impl FnMut(C, &str) -> D) -> impl FnMut(Work<C>) -> Work<D> {
    move |work| Work {
        capability: wrap(work.capability, &work.target),
        target: work.target,
        method: work.method,
        url: work.url,
        headers: work.headers,
        body: work.body,
        forced: work.forced,
        cacheable: work.cacheable,
    }
}

fn wrap_call<C, D>(mut wrap: impl FnMut(C, &str) -> D) -> impl FnMut(Call<C>) -> Call<D> {
    move |call| Call {
        capability: wrap(call.capability, &call.target),
        target: call.target,
        source: call.source,
        args: call.args,
    }
}
