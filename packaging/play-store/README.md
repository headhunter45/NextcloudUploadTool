# Google Play Listing (Draft)

Answers for the forms in the Play Console. Nothing here is submitted automatically. Check each answer against the current form, since you are the one who declares them.

## Before you start

- **Testing.** Personal developer accounts created after November 13, 2023 must first run a closed test with at least 12 testers for 14 days in a row ([Google's rules](https://support.google.com/googleplay/android-developer/answer/14151465)).
- **Signing key.** By default Google creates the key the app is signed with, and yours only signs uploads. The app from Play and the APK from GitHub then have different signatures, and switching between them means uninstalling first. To use one key everywhere, choose your own key on the Play app signing page **before** the first release to open testing or production. Google then holds a copy of it.
- **Upload** the `.aab` file from the GitHub release.

## ⚠️ Open question: the foreground service

[Google's guidance](https://support.google.com/googleplay/android-developer/answer/13392821) accepts `dataSync` foreground services for backup only if the user starts them, and gives "daily auto backup of all new photos" as an example of what is not accepted. This app uses the service in two cases:

1. The user taps **Sync now** or **Sync all**. This fits the guidance.
2. A long automatic sync, if the user turned on **Unrestricted background syncing** in the settings. (On Android 11 and older, also without that.) **This may be refused.**

The declaration below describes both. If Google refuses the second one, automatic syncs in the Play version have to run without the foreground service, where Android stops each one after about ten minutes and the next one continues with the remaining files.

## Store listing

| Field | Value |
|---|---|
| App name | [`title.txt`](../../fastlane/metadata/android/en-US/title.txt) (at most 30 characters) |
| Short description | [`short_description.txt`](../../fastlane/metadata/android/en-US/short_description.txt) (at most 80 characters) |
| Full description | [`full_description.txt`](../../fastlane/metadata/android/en-US/full_description.txt) (at most 4000 characters) |
| Icon, feature graphic, screenshots | [`images/`](../../fastlane/metadata/android/en-US/images) |
| App or game, category | App, Tools |
| Price | Free |
| Contact email | Yours; it is shown publicly |
| Website | https://headhunter45.github.io/NextcloudUploadTool/ |
| Privacy policy | https://github.com/headhunter45/NextcloudUploadTool/blob/develop/docs/android-privacy-policy.md |

## App content

| Form | Answer |
|---|---|
| Ads | No ads |
| App access | All features need a login to a Nextcloud server. Give the reviewers an account on a server they can reach, made for this purpose: server address, username and an app password. Path in the app: Accounts → Add account → Use an app password instead |
| Target audience | 18 and over is the simplest choice; the app is not made for children |
| News, health, financial features, government app | No |

### Data safety

Google counts every transfer off the device as "collection", with an exception for data that is end-to-end encrypted. The developer never receives anything, but the files do go to the user's server, so the careful answer is to declare them.

| Question | Answer |
|---|---|
| Does your app collect or share any of the required user data types? | Yes |
| Is all of the user data collected by your app encrypted in transit? | **No.** The app uses HTTPS whenever the server offers it, but lets the user go on without encryption after a warning, for servers in a home network |
| Do you provide a way for users to request that their data is deleted? | No. The developer has no data. Users delete their files on their own server |

| Data type | Collected | Shared | Optional | Purpose |
|---|---|---|---|---|
| Files and docs | Yes | No | Yes, users choose the folders | App functionality |
| Photos, Videos | Yes | No | Yes, users choose the folders | App functionality |
| Voice or sound recordings, Music files, Other audio files | Yes | No | Yes, users choose the folders | App functionality |
| User IDs (the Nextcloud username) | Yes | No | No | App functionality, Account management |

"Shared" is No because the files go where the user explicitly tells the app to send them. None of the data is processed only ephemerally. There are no analytics, crash reports or advertising IDs.

### Foreground service: `FOREGROUND_SERVICE_DATA_SYNC`

- **Use case:** Network transfer: Upload or download.
- **What it is used for:** "The app copies files between folders the user picked on the device and folders on the user's own Nextcloud server. When the user taps Sync now, the transfer runs as a foreground service with a notification that shows the progress and a Cancel button, so that it continues when the user leaves the app. Automatic syncs of folders the user set up run as ordinary WorkManager jobs. Only if the user turned on 'Unrestricted background syncing' does an automatic sync that lasts longer than 5 seconds use the service too, with the same notification."
- **If the task is deferred:** "The user tapped Sync now to have the files on the server or device now, for example before going offline or deleting them from the phone."
- **If the task is interrupted:** "Large files such as videos would never arrive, because an interrupted upload of a file starts over. The files on both sides would stay out of date without the user noticing."
- **Video:** Record a phone: open the app, tap a folder, tap **Sync now** with a few large files waiting, go to the home screen, open the notification shade and show the progress and the Cancel button. Google wants a link, for example an unlisted YouTube video.

### Battery optimization: `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`

[Android's documentation](https://developer.android.com/training/monitoring-device-state/doze-standby#exemption-cases) allows asking for this to apps whose "core function is scheduling automated actions, such as … new photo management". If Google asks:

"The app's core function is syncing folders automatically, such as backing up new photos to the user's own server. Android otherwise delays these syncs and stops them after about ten minutes, so large files never finish. The app works without the exemption and never asks for it by itself: the user has to open Settings → Unrestricted background syncing, where the app explains the effect first. Push messages are no alternative, since the changes happen on the device and the server is the user's own."
