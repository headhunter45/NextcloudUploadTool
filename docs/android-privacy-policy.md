# Privacy Policy: Folder Sync for Nextcloud

*Applies to the Android app "Folder Sync for Nextcloud" (`me.majinnaibu.NextcloudFolderSync`). Last changed: December 23, 2026.*

**The developer of this app receives no data from it.** There are no ads, no analytics, no tracking and no crash reports.

## What the app sends, and where

The app connects only to the Nextcloud servers whose addresses you enter. It sends them:

- your username and an app password, to log in
- the files in the folders you choose to sync, with their names, sizes, modification times and checksums
- your requests to list, create, rename, delete and download files in those folders

The connection is encrypted (HTTPS) if your server supports it. If it doesn't, the app warns you and connects only if you agree.

What happens to your data on a server is up to whoever runs it. When you log in with your browser, the login page belongs to that server.

## What stays on your device

- Your accounts. App passwords are encrypted with a key kept in the Android Keystore.
- Your settings, a list of the synced files with their sizes, dates and checksums, and a history of past syncs. The app needs these to notice changes and to show you what it did.

This data is left out of Android's backups.

## Permissions

The app can open only the folders you pick. It has no access to your other files, contacts, location, camera or microphone.

To sync new photos right away, Android tells the app that something in the shared storage changed. The app then looks for changes only in your folders.

## Deleting your data

Removing an account in the app deletes its password from the device and stops syncing its folders. Removing a folder deletes its settings and history. Uninstalling the app deletes everything the app stored. Files that were already synced stay where they are, on your device and on your server. To withdraw the app's access, delete its app password in your Nextcloud's security settings.

## Changes and questions

Changes to this policy are published on this page, and [its history](https://github.com/headhunter45/NextcloudUploadTool/commits/develop/docs/android-privacy-policy.md) shows them all. Please ask questions as an [issue on GitHub](https://github.com/headhunter45/NextcloudUploadTool/issues).
