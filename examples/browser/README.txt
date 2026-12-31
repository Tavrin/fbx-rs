FBX Inspector

Extract the ZIP and open FBX-Inspector.html in a modern browser.
The single file contains the WebAssembly loader, samples and notices.
You can copy it to another folder or use it without an internet connection.

If your browser restricts local files, keep the full folder together and run

    python3 serve.py

Open the printed address in a browser. Press Ctrl+C to stop the server.
Drop a file onto the page or choose Open FBX. Files stay in your browser.

Choose Terrain, Turbine, Sail or Twist, then search the hierarchy to select a mesh or
instance. Drag to rotate. Select Material IDs to highlight face assignments.
Choose a clip to scrub or play. Sail combines a linear skin and a blend shape.
Twist compares linear, dual-quaternion and half-blended skinning. At one
second, use the Mesh selector to compare the middle of the cylinder.
If a skin is unsupported, the preview shows the local mesh with a notice.

The preview samples up to 20,000 triangles from one mesh. Counts cover
the complete mesh. The file limit is 64 MiB with a 60-second timeout
per worker request. For license information, open site/notices.txt.

Project homepage
https://github.com/Tavrin/fbx-rs
