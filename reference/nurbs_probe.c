// Compare trusted, untrimmed fixtures with the locally pinned ufbx version.
// Emit triangle corners in source space, with their normals and knot UVs.
#include "ufbx.h"
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv)
{
    if (argc != 3) return 1;
    unsigned long steps = strtoul(argv[2], NULL, 10);
    if (steps < 1 || steps > 64) return 1;
    ufbx_load_opts load = { 0 };
    load.load_external_files = false;
    ufbx_error error;
    ufbx_scene *scene = ufbx_load_file(argv[1], &load, &error);
    if (!scene || (!scene->nurbs_surfaces.count && !scene->nurbs_curves.count)) return 2;
    ufbx_tessellate_surface_opts opts = { 0 };
    opts.span_subdivision_u = opts.span_subdivision_v = (uint32_t)steps;
    for (size_t s = 0; s < scene->nurbs_surfaces.count; ++s) {
        ufbx_mesh *mesh = ufbx_tessellate_nurbs_surface(
            scene->nurbs_surfaces.data[s], &opts, &error);
        if (!mesh) return 3;
        printf("o Surface_%zu\n", s);
        for (size_t i = 0; i < mesh->num_faces; ++i) {
            uint32_t ix[6];
            size_t count = ufbx_triangulate_face(ix, 6, mesh, mesh->faces.data[i]);
            if (count < 1 || count > 2) return 4;
            for (size_t j = 0; j < 3*count; ++j) {
                ufbx_vec3 p = ufbx_get_vertex_vec3(&mesh->vertex_position, ix[j]);
                ufbx_vec3 n = ufbx_get_vertex_vec3(&mesh->vertex_normal, ix[j]);
                ufbx_vec2 uv = ufbx_get_vertex_vec2(&mesh->vertex_uv, ix[j]);
                printf("%.17g %.17g %.17g %.17g %.17g %.17g %.17g %.17g\n",
                    p.x, p.y, p.z, n.x, n.y, n.z, uv.x, uv.y);
            }
        }
        ufbx_free_mesh(mesh);
    }
    ufbx_tessellate_curve_opts co = { 0 };
    co.span_subdivision = steps;
    for (size_t c = 0; c < scene->nurbs_curves.count; ++c) {
        ufbx_line_curve *line = ufbx_tessellate_nurbs_curve(
            scene->nurbs_curves.data[c], &co, &error);
        if (!line) return 5;
        printf("o Curve_%zu\n", c);
        for (size_t i = 0; i < line->point_indices.count; ++i) {
            uint32_t ix = line->point_indices.data[i];
            ufbx_vec3 v = line->control_points.data[ix];
            printf("%.17g %.17g %.17g\n", v.x, v.y, v.z);
        }
        ufbx_free_line_curve(line);
    }
    ufbx_free_scene(scene);
    return 0;
}
