FBX Inspector

Extract the entire folder, then run

    python3 serve.py

Open the printed address in a browser. Drop an FBX onto the page or choose
Open FBX. Press Ctrl+C in the terminal to stop the server. Files are read
inside the browser. No Rust, Node or internet connection is required to run.

The preview shows local triangles of the largest mesh using height colors.
It samples up to 20,000 triangles, without materials, skinning or animation.
Scene metrics cover all meshes. Pose evaluation is checked independently.
This example accepts up to 64 MiB per file, with a 60-second timeout.

https://github.com/Tavrin/fbx-rs/tree/main/examples/browser
