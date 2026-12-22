# Wanderer 1.5 Pins transfer on Linux

Wanderer 1.5 does not have a Pins exporter. For a list you have explicitly prepared, save a local JSON file in this format. Replace the example with absolute Linux folder paths in the order you want:

```json
{
  "format": "wanderer-pins-transfer",
  "version": 1,
  "source": "1.5.0",
  "platform": "linux",
  "scope": "native",
  "pins": ["/example/Projects", "/example/Archive"]
}
```

1. In the native Linux preview, open **Settings → Import Pins…** under **Transfer**.
2. Enter the full path of the JSON file and choose **Review file**.
3. Check the displayed references and their order, then choose **Apply Pins**. The source details in the file are declarations, not verified provenance.

The whole list must validate. At most 16 references are accepted; exact duplicates keep their first occurrence, and unavailable folders remain as Pins. The app does not open or check these folders until you open a Pin as usual. The import never reads the old app’s profile. It only creates initially absent GPUI sidebar settings, never merges or replaces them, even when the saved sidebar is empty. If the existing GPUI profile directory is unavailable or cannot be verified, Apply is not offered. It does not change Places order, Tree mode or open tabs. Windows import is not available.
