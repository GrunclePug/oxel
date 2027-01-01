// Only a nearby transparent pane resolves ground between the ray vertices.
// Keep the mean colour for the light transport passes and distant scenery.
struct PaneCover {
    scans:vec3i,
    share:vec3f,
    turf:f32,
    wet:f32,
    tag:f32,
}

fn pane_cover(codes:vec3u,uv:vec2f)->PaneCover {
    let scans=vec3i(codes & vec3u(7u))-vec3i(1);
    // Road posts carry visible asphalt and dampness. Elsewhere the
    // same bits encode turf and exposure.
    let roads=scans==vec3i(NAT_ASPHALT);
    let high=codes>>vec3u(3u);
    let top=vec3f(high>>vec3u(3u))*(1./3.);
    let low=vec3f(high & vec3u(7u));
    let exposed=vec3f(1.-uv.x-uv.y,uv)*select(top,(low+1.)*(1./8.),roads);
    let grass=select(low*(1./7.),vec3f(0.),roads);
    let asphalt=select(vec3f(0.),exposed,roads);
    let wet=dot(asphalt,top)/max(dot(asphalt,vec3f(1.)),1e-6);
    var share=exposed*(1.-grass);
    // Combine coincident lookups before reading a scan, even when
    // neighbouring posts have different amounts of snow or grass.
    if scans.y==scans.z {share.y+=share.z; share.z=0.;}
    if scans.x==scans.z {share.x+=share.z; share.z=0.;}
    if scans.x==scans.y {share.x+=share.y; share.y=0.;}
    // Wetness is applied locally after sharing the dry texture.
    let keys=select(codes,codes & vec3u(63u),roads);
    let tag=select(0.,f32(keys.x),all(keys==vec3u(keys.x)));
    return PaneCover(scans,share,dot(exposed,grass),wet,tag);
}

// Only texture variation is shared. Wetness, mean colour and the
// triangle normal stay with their own ray.
struct PaneDetail {ratio:vec3f, slope:vec3f, asphalt:vec3f}

// A pixel reflected from a flat pane spreads on the way to it and
// then to the hit. Stretch its footprint along the ground at grazing
// angles. Explicit gradients also work beside the silhouette of a tree.
fn pane_sample(p:vec3f,n:vec3f,way:vec3f,width:f32,cover:PaneCover)->PaneDetail {
    let view=abs(dot(way,n));
    var along=way;
    if view>0.999 {along=select(vec3f(1.,0.,0.),vec3f(0.,0.,1.),abs(n.x)>0.8);}
    let across=normalize(cross(n,along));
    var g:Ground;
    g.n=n;
    g.p=p;
    g.dx=across*width;
    g.dy=cross(n,across)*(width/max(0.0625,view));
    g.pixel=sqrt(width*length(g.dy));
    let axes=nat_axes(n);
    // All soil layers here refer to one spot in the same noise field.
    var offsets:NatPatch;
    if any((cover.share>vec3f(0.)) & (cover.scans!=vec3i(NAT_ROCK))) {offsets=nat_patch(p);}
    var ratio=vec3f(1.);
    var slope=vec3f(0.);
    var asphalt=vec3f(0.);
    for(var i=0;i<3;i++){
        let weight=cover.share[i];
        let id=cover.scans[i];
        if weight>0. && id>=0 {
            if id==NAT_ASPHALT {
                let road=nat_asphalt_on(g,offsets);
                // The shoulder already contains both road and verge.
                // Replace just the asphalt contribution there. Only a
                // fully paved footprint can replace the whole colour.
                if weight>=0.99999 {
                    ratio=vec3f(0.);
                    asphalt=road.color;
                } else {
                    asphalt+=weight*(road.color-nat_bitumen(frame.picture.road_age));
                }
                slope+=weight*road.slope;
            } else {
                var shift:NatPatch;
                if id!=NAT_ROCK {shift=offsets;}
                let scan=nat_scan_on(id,axes,fine(p),g.dx,g.dy,shift);
                ratio+=weight*(scan.ratio-1.);
                slope+=weight*scan.slope*frame.picture.ground_height_of_lumps;
            }
        }
    }
    if cover.turf>0. {
        let long=length(g.dy);
        let tufts=0.46*nat_tuft(p,long);
        let clumps=(1.-smoothstep(0.17,0.62,long))*noise_at(p,2,vec3f(10.,13.,1.));
        let grass=tufts+0.22*clumps;
        ratio+=vec3f(cover.turf*clamp(0.24*grass.w,-0.7,1.));
        slope+=cover.turf*0.34*grass.xyz;
    }
    return PaneDetail(ratio,slope,asphalt);
}

fn pane_ground(triangle:RayGround,hit:RayIntersection,p:vec3f,way:vec3f,pane:vec3f,eye:f32)->Surface {
    let base=triangle.base;
    var cover:PaneCover;
    var width=0.;
    var sign=0.;
    if any(triangle.patterns!=vec3u(0u)) {
        cover=pane_cover(triangle.patterns,hit.barycentrics);
        width=max(0.001,(eye+hit.t)*frame.falls[6].w);
        sign=select(1.,-1.,ray_corner(pane).x>0.);
    }
    let needs_scan=(cover.turf+dot(cover.share,vec3f(1.)))>0.;
    if !pane_active(needs_scan) {return base;}
    // A horizontal pair may share one filtered sample at its midpoint.
    // Require the same material, normal and footprint on both sides.
    // On devices without quad exchange a pixel sees itself and never pairs.
    let key=sign*cover.tag;
    let other=beside_pane(vec4f(p,key));
    let neighbour=beside_pane(vec4f(base.n,width));
    let radius=min(0.018,1.5*min(width,neighbour.w));
    let pair=key!=0. && other.w == -key && dot(base.n,neighbour.xyz)>0.999
        && distance(p,other.xyz)<=radius;
    var sample:PaneDetail;
    if needs_scan && (!pair || sign>0.) {
        let at=select(p,0.5*(p+other.xyz),pair);
        sample=pane_sample(at,base.n,way,width,cover);
    }
    let other_ratio=beside_pane(vec4f(sample.ratio,0.));
    let other_slope=beside_pane(vec4f(sample.slope,0.));
    let other_asphalt=beside_pane(vec4f(sample.asphalt,0.));
    if !needs_scan {return base;}
    if pair && sign<0. {sample=PaneDetail(other_ratio.xyz,other_slope.xyz,other_asphalt.xyz);}
    let bend=sample.slope-base.n*dot(base.n,sample.slope);
    let tilted=normalize(base.n-bend*min(1.,1.6/max(length(bend),1e-4)));
    let damp=mix(vec3f(1.),NAT_WET,cover.wet);
    let colour=clamp(base.colour*sample.ratio+sample.asphalt*damp,vec3f(0.),vec3f(0.95));
    let fade=(1.-smoothstep(4.,8.,eye))*(1.-smoothstep(24.,48.,hit.t));
    let normal=normalize(mix(base.n,tilted,fade));
    return Surface(normal,mix(base.colour,colour,fade));
}
