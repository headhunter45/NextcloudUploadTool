# Android App Guide

**Folder Sync for Nextcloud** keeps folders on an Android device in sync with your Nextcloud: photos, documents, notes or anything else. It has no ads and no tracking, and uses the same sync engine as [`nut sync`](cli-reference.md#3-nut-sync). See [Installation](installation.md#android) for how to get it. It needs Android 8.0 or later.

![The list of synced folders](assets/android-folders.png)

---

## 1. Connect Your Nextcloud

1. Open **Accounts** and tap **Add account**.
2. Enter your server's address. `cloud.example.com` is enough; the app finds the rest.
3. Tap **Log in with your browser** and grant access there. Or choose **Use an app password instead**, with one you created in Nextcloud under *Settings → Security*.

If the server has no encrypted connection (HTTPS), the app warns you before it continues. You can add several accounts.

---

## 2. Set Up a Folder

In **Folders**, tap **Add folder**, pick a folder on the device and one in Nextcloud, and choose:

- **What to sync:** the direction, explained below
- **Sync deletions:** whether deleting a file on one side deletes it on the other
- **If a file changed on both sides:** keep both versions, let one side win, or decide later for each file
- **Sync automatically** and **How often:** every 15 minutes to once a day
- **Sync new files right away:** usually within seconds, for example for new photos
- **Only on Wi-Fi**, **Only while charging**, and which files to leave out

What the directions do:

- **Upload only:** Files on this device are copied to Nextcloud
- **Download only:** Files in Nextcloud are copied to this device
- **Both ways:** Changes on either side are copied to the other
- **Make Nextcloud match this device:** Changes made in Nextcloud are undone
- **Make this device match Nextcloud:** Changes made on this device are undone

![Settings of a folder](assets/android-folder-settings.png)

Android doesn't let apps use the top level of the storage or the *Download* folder itself. Choose a folder inside them.

---

## 3. Syncing

Tap a folder to sync it now, to see a **Preview** of what a sync would change, and to look through its history, including any errors. **Sync all** syncs every folder.

If files changed on both sides and you chose to decide later, tap **Resolve conflicts** to pick this device's version, the one in Nextcloud, or both.

![A folder and its history](assets/android-history.png)

---

## 4. If Automatic Syncs Are Late or Stop

Android decides when background work runs, so a scheduled sync can start later than planned, above all when the device lies unused. It also stops a long background sync after about ten minutes; the next one goes on with the remaining files.

If you sync very large files or want more punctual syncs, turn on **Settings → Unrestricted background syncing**. This may use more battery. Some manufacturers have battery settings of their own that stop background apps; [dontkillmyapp.com](https://dontkillmyapp.com) describes them.

---

## 5. Privacy

The app talks only to the servers you add and sees only the folders you pick. See the [privacy policy](android-privacy-policy.md).
