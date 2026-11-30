# Putting glassmail on Google Play

From zero to live takes about three weeks, mostly waiting: 1 to 3 days for Google to check your identity, then at least 14 days of closed testing (a rule for new personal accounts), then a review of a few hours to about a week.

Rules checked on 30 November 2026. Google changes them often, so read each Play Console page as you go.

## Before you start (about 1 hour)

1. **Make the repository public**, or put `PRIVACY.md` on any public web page. Google needs a privacy policy URL it can open.
2. **Find 12 or more testers.** New personal developer accounts must run a closed test with at least 12 people opted in for 14 days in a row before the app can go public. Ask 15 or more, because some will drop out. Friends with Android phones are enough; each one needs a Google account.
3. **Make a test mail account for Google's reviewers.** glassmail does nothing without a mail account, so the reviewers need one. Any free mailbox with IMAP works. Its address and password go in the Play Console under App access.

## 1. Developer account (15 minutes, then 1 to 3 days of waiting)

1. Open https://play.google.com/console/signup and choose a **personal** account.
2. Pay the one-time registration fee (US$25).
3. Verify your identity with a government photo ID, and verify your phone and email.
4. Wait for the "identity verified" email.

## 2. Upload key (10 minutes)

The upload key proves that an update comes from you. Google keeps the real app signing key (Play App Signing), so a lost upload key can be reset, but it takes days.

1. Run `packaging/android/make-upload-key.sh` and pick two strong passwords.
2. Save the `.jks` file and both passwords in your password manager (Bitwarden). Never commit them.

## 3. Signed app bundle (10 minutes)

Google Play takes `.aab` files, not `.apk`. Build the signed release bundle as the README's Android section says (the signing variables point at your `.jks`). The result goes in `src-tauri/gen/android/app/build/outputs/bundle/`.

Google requires new apps to target Android 16 (API level 36); the build is set up for that.

## 4. Create the app (30 minutes)

In the Play Console:

1. **Create app**: name `glassmail`, default language English, App, Free.
2. **App content** (left menu), answer each section:
   - Privacy policy: the public URL of `PRIVACY.md`.
   - Ads: no ads.
   - App access: "All or some functionality is restricted", then add the reviewers' test mail account with a short note: "Add an account with this address and password on the first screen."
   - Content rating: fill in the questionnaire; glassmail is a Communication app with no violence, gambling or user-to-user chat inside the app.
   - Target audience: 18 and over (simplest for a mail app).
   - Data safety: copy the answers from `listing.md` (nothing collected, nothing shared, encrypted in transit).
   - News app, government app, financial features, health: no.
3. **Main store listing**: paste the texts from `listing.md` (add Polish under Translations), upload `graphics/icon-512.png`, `graphics/feature-1024x500.png` and at least two phone screenshots (`graphics/phone-*.png`).
4. Category: Communication. Contact email: one you're happy to show publicly.

## 5. Closed test (14 days)

1. **Testing, Closed testing**, create a track.
2. Upload the `.aab` and write a short release note ("First test version").
3. Add testers: an email list, or a Google Group they join.
4. Send them the opt-in link from the track page. Each tester must open the link, accept, install glassmail from Play and keep it installed.
5. Wait 14 days with 12 or more people opted in the whole time. Upload fixes to the same track whenever you like; that doesn't reset the clock.

## 6. Go public (15 minutes, then the review)

1. After 14 days, the Dashboard shows **Apply for production**. Answer the questions about the test (who tested, what you changed because of their feedback).
2. Once that's approved: **Production, Create new release**, choose the same or a newer `.aab`, roll out.
3. Google reviews it (a few hours to about 7 days). When it's approved, glassmail is on Google Play.

## Each update after that

1. Raise the version (Android `versionCode` must always go up).
2. Build the signed `.aab`.
3. Production, Create new release, upload, roll out.
