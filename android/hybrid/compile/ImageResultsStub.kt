@file:Suppress("UNUSED_PARAMETER")

package exact.android.images

typealias ImageTarget = Any
typealias ImageEventHost = Any
internal typealias FlightTargets = Any

internal fun ImageStore.beginTargets() = false
internal fun ImageStore.demandTarget(spec: ImageDemandSpec, key: ImageCacheKey?) = false
internal fun ImageStore.flushTargets() {}
internal fun ImageStore.reportCached(spec: ImageDemandSpec?, loaded: Boolean) = false
internal fun ImageStore.finishFlight(flight: ImageStore.Flight) = false
internal fun ImageStore.Flight.listen(spec: ImageDemandSpec?) {}
internal fun ImageStore.Flight.decoded(key: ImageCacheKey) {}
