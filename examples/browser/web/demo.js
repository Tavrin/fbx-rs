// An original triangulated terrain tile. Generate real ASCII FBX so the
// sample takes exactly the same path through the loader as a local file.
export function makeSample() {
  const vertices = [], indices = [];
  const nx = 28, nz = 22;
  const point = (i, j) => i + j * (nx + 1);
  function face(a, b, c) { indices.push(a, b, -c - 1); }
  for (let j = 0; j <= nz; ++j) {
    for (let i = 0; i <= nx; ++i) {
      const x = i - nx / 2, z = j - nz / 2;
      const peak = (u, v, h) => h - Math.hypot((x-u)*0.93, (z-v)*1.13);
      const h = Math.max(peak(-7, 0, 7.3), peak(-2, -3, 10.1), peak(6, -2, 8.6),
        peak(2, 3, 6), peak(-4, 5, 4.8), peak(8, 4, 3.3));
      const noise = Math.sin(i*7.7+j*3.1) * 0.48 + Math.cos(i*1.1-j*9.3) * 0.37;
      vertices.push(x, Math.max(0, Math.round((h + noise)*100)/100), z);
      if (i && j) {
        const a = point(i-1, j-1), b = point(i-1, j), c = b+1, d = a+1;
        if ((i+j)%2) { face(a,b,c); face(c,d,a); }
        else { face(a,b,d); face(b,c,d); }
      }
    }
  }
  const rim = [];
  for (let j=0; j<nz; ++j) rim.push(point(0,j));
  for (let i=0; i<nx; ++i) rim.push(point(i,nz));
  for (let j=nz; j>0; --j) rim.push(point(nx,j));
  for (let i=nx; i>0; --i) rim.push(point(i,0));
  const bottom = vertices.length/3;
  for (const p of rim) vertices.push(vertices[3*p], -1.6, vertices[3*p+2]);
  const center = vertices.length/3;
  vertices.push(0, -1.6, 0);
  rim.forEach((a,i) => {
    const j = (i+1)%rim.length;
    face(a, bottom+i, rim[j]);
    face(rim[j], bottom+i, bottom+j);
    face(center, bottom+j, bottom+i);
  });
  const text = `; FBX 7.4.0 project file
FBXHeaderExtension: {
  FBXVersion: 7400
}
GlobalSettings: {
  Properties70: {
    P: "UnitScaleFactor", "double", "Number", "", 100
  }
}
Objects: {
  Geometry: 1, "Geometry::Peak", "Mesh" {
    Vertices: *${vertices.length} { a: ${vertices.join(",")} }
    PolygonVertexIndex: *${indices.length} { a: ${indices.join(",")} }
  }
  Model: 2, "Model::Peak", "Mesh" { }
}
Connections: {
  C: "OO",1,2
  C: "OO",2,0
}
`;
  return new File([text], "Ridgeline.fbx");
}
