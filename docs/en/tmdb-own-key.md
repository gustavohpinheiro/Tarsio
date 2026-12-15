# Use your own TMDb key

The app can query TMDb to show descriptions, cast, photos, and ratings for movies and series. This helps identify titles and fill in catalogue details.

By default, when the installed version was built with a project server that provides this feature, the app uses it automatically. You do not need to create an account or enter a key in that case. If the build does not include that server, or you prefer your own key, follow the steps below. Using your own key is optional.

## Get a key

1. Create a free TMDb account.
2. In your account settings, request an API key. Choose non-commercial use and provide the information TMDb asks for.
3. If offered, prefer the **API Read Access Token** (version 4). Treat the key like a password: do not publish it or share it with others.

## Enter the key on a TV

1. Open **Settings**.
2. Select **TMDb (optional)**.
3. Select **TMDb key (optional)** and enter your key with the TV keyboard.
4. Save. If available, select **Test key** to check it.

The key is hidden after it is saved. It is stored only on this device. The app uses it to query TMDb; the app continues to work without it, but this feature may not be available.

## Android TV

1. Open **Settings** in the app.
2. Tap **TMDb (optional)**.
3. Choose **TMDb key (optional)**, enter your key, and save.
4. Select **Test key**, if shown, to check it.

On Android TV, the key is stored in the device's secure storage. It is not included in app exports.

## Replace or remove the key

To replace it, go to **Settings > TMDb (optional) > TMDb key** and enter the new key. To remove it, open the same screen and choose **Remove the TMDb key**. Without your own key, the app returns to the behavior available in that build, which may include the project server.

This app uses the TMDb API but is not endorsed or certified by TMDb.
