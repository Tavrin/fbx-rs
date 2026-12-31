// Orthographic, two-sided preview. Interpolate depth at pixel centers so a
// long triangle can pass behind another one even when its center is closer.
function rasterize({xy, color}, scale, width, height, depths, data, line) {
  const ax = width/2 + xy[0]*scale, ay = height/2 + xy[1]*scale;
  const bx = width/2 + xy[3]*scale, by = height/2 + xy[4]*scale;
  const cx = width/2 + xy[6]*scale, cy = height/2 + xy[7]*scale;
  const area = (bx-ax)*(cy-ay) - (by-ay)*(cx-ax);
  if (!area) return;
  // An evaluated translation can move the selection outside the first frame.
  const x0 = Math.max(0, Math.ceil(Math.min(ax,bx,cx)-.5));
  const x1 = Math.min(width-1, Math.floor(Math.max(ax,bx,cx)-.5));
  const y0 = Math.max(0, Math.ceil(Math.min(ay,by,cy)-.5));
  const y1 = Math.min(height-1, Math.floor(Math.max(ay,by,cy)-.5));
  const da = (by-cy)/area, db = (cy-ay)/area;
  // Barycentric edge thresholds give screen-space wire widths.
  const wa = line*Math.hypot(by-cy,cx-bx)/Math.abs(area);
  const wb = line*Math.hypot(cy-ay,ax-cx)/Math.abs(area);
  const wc = line*Math.hypot(ay-by,bx-ax)/Math.abs(area);
  for (let y=y0; y<=y1; ++y) {
    let a = da*(x0+.5-cx) + (cx-bx)*(y+.5-cy)/area;
    let b = db*(x0+.5-cx) + (ax-cx)*(y+.5-cy)/area;
    for (let x=x0; x<=x1; ++x, a+=da, b+=db) {
      const c = 1-a-b;
      if (a < -1e-9 || b < -1e-9 || c < -1e-9) continue;
      const z = a*xy[2] + b*xy[5] + c*xy[8];
      const i = y*width+x;
      if (z <= depths[i]) continue;
      depths[i] = z;
      const edge = line && (a<wa || b<wb || c<wc);
      data[4*i] = edge ? 18 : color[0];
      data[4*i+1] = edge ? 38 : color[1];
      data[4*i+2] = edge ? 51 : color[2];
      data[4*i+3] = 255;
    }
  }
}

// Diagnostic colors identify slots. No material shaders or texture URLs.
export const palette = [[106,204,205],[255,144,74],[236,224,181],[169,144,231],[219,93,135],[121,204,128]];

export function preview(canvas, wire, reset) {
  const ctx = canvas.getContext("2d");
  const layer = document.createElement("canvas");
  const surface = layer.getContext("2d");
  let depths, image;
  let faces = [], yaw, pitch, drag, frame, source, center, matrix, anchor, radius;
  let paint, focus;
  function refresh() {
    if (!frame) frame = requestAnimationFrame(draw);
  }
  function home() {
    anchor = null;
    radius = 0;
    yaw = 0.53;
    pitch = 0.48;
    refresh();
  }
  function rotate(dx, dy) {
    yaw += dx;
    pitch = Math.max(-1.5, Math.min(1.5, pitch + dy));
    refresh();
  }
  reset.onclick = home;
  wire.onclick = () => {
    wire.ariaPressed = wire.ariaPressed === "true" ? "false" : "true";
    refresh();
  };
  canvas.onpointerdown = e => {
    canvas.setPointerCapture(e.pointerId);
    drag = e;
  };
  canvas.onlostpointercapture = () => { drag = null; };
  canvas.onpointermove = e => {
    if (drag?.pointerId !== e.pointerId) return;
    rotate((drag.clientX-e.clientX)/110, (e.clientY-drag.clientY)/110);
    drag = e;
  };
  canvas.onkeydown = e => {
    const delta = {ArrowLeft:[0.1,0],ArrowRight:[-0.1,0],ArrowUp:[0,0.1],ArrowDown:[0,-0.1]}[e.key];
    if (delta) { e.preventDefault(); rotate(...delta); }
  };
  new ResizeObserver(refresh).observe(canvas);

  function draw() {
    frame = null;
    const w = canvas.clientWidth, h = canvas.clientHeight, ratio = Math.min(2, devicePixelRatio);
    canvas.width = w*ratio;
    canvas.height = h*ratio;
    ctx.setTransform(ratio,0,0,ratio,w*ratio/2,h*ratio/2);
    ctx.fillStyle = "#b5d7ee26";
    for (let x=0; x<w; x+=26) {
      for (let y=0; y<h; y+=26) ctx.fillRect(x-w/2,y-h/2,1.3,1.3);
    }
    if (!faces.length || !w || !h) return;
    const c = Math.cos(yaw), s = Math.sin(yaw), u = Math.cos(pitch), v = Math.sin(pitch);
    let extent = 0, coverage = 0;
    // Keep a fixed world-space frame across samples. A fresh fit every
    // tick would hide translations and scale changes.
    const m = matrix;
    const origin = m && center.map((_,j) => m[j]*center[0]+m[j+3]*center[1]+m[j+6]*center[2]+m[j+9]);
    const fit = m && !anchor;
    if (fit) anchor = origin;
    const delta = m && origin.map((x,j) => x-anchor[j]);
    for (const f of faces) {
      f.color = !paint ? f.height : focus<0 || focus===f.slot ? f.tint : [51,69,80];
      for (let i=0; i<9; i+=3) {
        const X = f.p[i], Y = f.p[i+1], Z = f.p[i+2];
        const x = m ? m[0]*X+m[3]*Y+m[6]*Z+delta[0] : X;
        const y = m ? m[1]*X+m[4]*Y+m[7]*Z+delta[1] : Y;
        const z = m ? m[2]*X+m[5]*Y+m[8]*Z+delta[2] : Z;
        if (fit) radius = Math.max(radius,Math.hypot(x,y,z));
        const d = s*x + c*z;
        const px = c*x - s*z, py = v*d - u*y;
        f.xy[i] = px;
        f.xy[i+1] = py;
        f.xy[i+2] = d*u + v*y;
        extent = Math.max(extent, Math.abs(px)/(w*.43), Math.abs(py)/(h*.38));
      }
      const [a,b,,d,e,,g,k] = f.xy;
      coverage += (Math.max(a,d,g)-Math.min(a,d,g))*(Math.max(b,e,k)-Math.min(b,e,k));
    }
    if (!extent || !Number.isFinite(extent)) return;
    if (m && radius) extent = radius / Math.min(w*.43,h*.38);
    // Supersample small views. Limit both scratch space and overdraw for
    // highly overlapping files, keeping projection and depth in one space.
    const density = Math.min(2, Math.sqrt(2000000/(w*h)), extent*Math.sqrt(20000000/coverage));
    const width = Math.max(1, Math.ceil(w*density));
    const height = Math.max(1, Math.ceil(h*density));
    if (!image || layer.width !== width || layer.height !== height) {
      layer.width = width;
      layer.height = height;
      depths = new Float64Array(width*height);
      image = surface.createImageData(width,height);
    }
    depths.fill(-Infinity);
    image.data.fill(0);
    const line = wire.ariaPressed === "true" ? .55*density : 0;
    for (const f of faces) {
      rasterize(f,density/extent,width,height,depths,image.data,line);
    }
    surface.putImageData(image,0,0);
    ctx.drawImage(layer,-w/2,-h/2,w,h);
  }
  return (points, options = {}) => {
    paint = options.paint;
    focus = options.focus;
    const refit = options.refit || Boolean(matrix) !== Boolean(options.matrix);
    matrix = options.matrix;
    if (source===points) {
      if (refit) home();
      else refresh();
      return;
    }
    source = points;
    const lo = [Infinity,Infinity,Infinity], hi = lo.map(x => -x);
    points.forEach((v,i) => {
      lo[i%3] = Math.min(lo[i%3],v);
      hi[i%3] = Math.max(hi[i%3],v);
    });
    center = lo.map((v,i) => (v+hi[i])/2);
    faces = [];
    for (let i=0; i<points.length; i+=9) {
      const p = Array.from(points.subarray(i,i+9), (x,j) => x-center[j%3]);
      const a = p[3]-p[0], b = p[4]-p[1], c = p[5]-p[2];
      const d = p[6]-p[0], e = p[7]-p[1], f = p[8]-p[2];
      const x = b*f-c*e, y = c*d-a*f, z = a*e-b*d;
      const light = (-x*.75 + y*.6 + z*.25) / (Math.hypot(x,y,z) || 1);
      const t = .5 + (p[1]+p[4]+p[7]) / (3*(hi[1]-lo[1] || 1));
      const rgb = t>.76 ? [242,244,235] : t>.58 ? [248,156,87] : t>.44 ? [211,100,54]
        : t>.3 ? [72,143,143] : t>.16 ? [54,123,136] : t>.12 ? [54,159,183] : [61,92,112];
      const height = rgb.map(n => Math.round(n*(.72+.35*light)));
      const slot = options.slots?.[i/9] ?? 0;
      const tint = palette[slot%palette.length].map(n => Math.round(n*(.84+.16*light)));
      faces.push({p, slot, height, tint, xy: new Float64Array(9)});
    }
    if (refit || !matrix) home();
    else refresh();
  };
}
