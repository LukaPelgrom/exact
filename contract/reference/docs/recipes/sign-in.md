# Recipe: Sign in with Apple and Google

On the **web**, list `@exact/sign-in` in `packages` in `app.json`. Put
each client ID under `config["@exact/sign-in"]` and its grant in
`grants`. Load the provider's browser SDK before calling the operation.

| Provider | Grant | Client ID key | SDK global | Contract operation |
| --- | --- | --- | --- | --- |
| Apple | `signin.apple` | `apple.clientId` | `AppleID.auth` | `signInWithApple` |
| Google | `signin.google` | `google.serverClientId` | `google.accounts.id` | `signInWithGoogle` |

Send the operation from a user action with a fresh `nonce` of 16 to 256
bytes. The [credential](../../../../modules/PACKAGES.md#exactsign-in)
contains the provider, user ID and identity token. Have your server check
the token and nonce. The web adapter can report Apple's credential state
for this session.

**iOS, Android, macOS and Linux** refuse these standard package calls
from Contract. Native Apple and Android Google sign-in are planned in
LLP 1209.003 D1. For the built-in account flow on iOS, Linux and the
web, see [OAuth sign-in](oauth.md).
