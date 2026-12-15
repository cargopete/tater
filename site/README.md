# site

The landing page at https://tato-lang.vercel.app, from #36. Static HTML and CSS, no build step.

- `./transcript.sh path/to/tato` rewrites the two terminal blocks in `index.html` from a real run. It needs a tato with `tato new` (#37).
- `og.png` is a 1200x630 screenshot of `og.html`, served from this directory.
- Demo GIFs in `assets/` are copied from `examples/demos/*/demo.gif` (#75); the `-still.png` frames are shown when the visitor asks for reduced motion.
- Fonts are self-hosted under the SIL Open Font License, in `assets/fonts/OFL.txt`.

Deploy from this directory with `vercel deploy --prod`.
