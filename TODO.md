# Jeremy's TODO for OpenRig

- [ ] Parallel downloads when selecting all from a gear in TONE3000 and Rig Store be possible without rate limiting and would it add noticeable speed? (Likely for Rig store, unlikely for TONE3000) (Does rust/tokio have a C# Parallel.ForEachAsync equivalent?)
- [ ] Add Trash button on bottom banner of an editor item. It appears that this was once a feature since I could see its implementation in this photo https://docs.openrig.eu/_astro/split-menu.CQfNi8tX_MWnwc.webp
- [ ] Don't close bottom banner of an item when clicking on it's background
- [ ] Button for new Blank preset button
- [ ] Debounce search inputs for TONE3000 and rig store so each type doesn't trigger an http request
- [ ] The `It needs a cabinet .wav in ~/.local/share/pedalboard/models,` should also include and "...or download from TONE3000 or Rig Store" with a button for each to avoid confusion.
