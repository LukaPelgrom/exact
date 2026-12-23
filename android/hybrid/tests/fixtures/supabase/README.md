# Send a batch to Supabase from Android

Copy this directory into a new app. The example creates an anonymous user on
first launch. **Send two notes** runs [a TypeScript function](app.ts) that
inserts both notes in one POST. [The module](modules/supabase/) owns the
credentials, the HTTPS origin and the table. The app supplies only the
login identifier and up to 100 note bodies of 1 to 2,048 UTF-16 units each.

## Use a test project

1. Enable [anonymous sign-ins](https://supabase.com/docs/guides/auth/auth-anonymous).
   Review policies for the `authenticated` role, which includes anonymous users.
   This example has no CAPTCHA support.
2. Use a fresh project with the Data API enabled. Create the table and
   [row security policy](https://supabase.com/docs/guides/database/postgres/row-level-security)
   below. The server assigns the author.
3. In [Provider.kt](modules/supabase/android/Provider.kt), replace `PROJECT`
   with the project reference from `https://<ref>.supabase.co` and
   `PUBLISHABLE_KEY` with the [publishable key](https://supabase.com/docs/guides/getting-started/api-keys).
   Only use a key starting with `sb_publishable_`. Anyone can read it in the APK.

```sql
create table public.notes (
  id uuid primary key default gen_random_uuid(),
  author uuid not null default auth.uid(),
  body text not null
);
alter table public.notes enable row level security;
grant insert on public.notes to authenticated;
create policy "insert own notes" on public.notes for insert
  to authenticated with check (author = (select auth.uid()));
```

With the [Android build tools](../../../../../docs/site/pages/platforms/android.md)
installed, run `exact check android` and `exact build android --profile app-drop`
from this directory. Install the APK and send a batch. Close and reopen
the app, send another batch and check that all four rows have the same
author. Sign out and reopen. The app should stay signed out. A new guest
session creates a different user. **Signing out loses access to the
anonymous account.**

## How the session survives a restart

- `openSession(createAfterSignOut=false)` restores a random login identifier.
  A missing file starts the first login. A signed-out record returns an empty
  string until the user chooses to start again. An unreadable record fails.
  **Reopen** retries the read. If a new signup fails after sign-out,
  **Start a new guest session** retries that signup.
- `pushNotes` checks the login under a lock shared across launches. A token
  with at most 60 seconds left triggers one [refresh](https://supabase.com/docs/guides/auth/sessions).
  The module checks the user and saves both tokens before sending. If the
  reply is lost, check the table before retrying. Inserts can duplicate rows.
- `signOut` saves the signed-out record first. It refreshes once if the token
  has at most 60 seconds left, then asks Supabase to [revoke this session](https://supabase.com/docs/guides/auth/signout).
  If either request fails, the app shows **Signed out locally**. The server
  session may still be active. Old calls cannot write or sign out a later login.

Android keeps the encryption key in the [Keystore](https://developer.android.com/privacy-and-security/keystore)
and the encrypted record in [noBackupFilesDir](https://developer.android.com/identity/data/autobackup).
`exact test` supplies replies to the app. The [JVM test](../../jvm/SupabaseTest.kt)
uses a test key and a fake service. Device storage and live requests need
a separate test on Android.
