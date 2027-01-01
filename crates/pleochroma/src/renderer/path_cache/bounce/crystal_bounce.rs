//! Expand the crystal boundary's physical channels along the hero's geometry.

use super::{BounceInput, Child, EventKind, PathState, mean_intensity};
use crate::{
    optics::{
        polarization::StokesVector,
        raytracer::{
            FieldSolveFailures,
            refraction::{
                SolvedHeroMode,
                boundary::{
                    BoundaryChannel, BoundaryChannels, BoundaryCrystal, BoundaryFailure,
                    BoundaryIncident, solve_crystal_boundary_checked,
                },
            },
        },
    },
    renderer::path_cache::record::COMB_LEN,
};

/// Every channel's response, and the channels whose solve ended without one (their energy is
/// lost, not measured as black).
fn responses(
    b: &BounceInput<'_, '_>,
) -> ([Option<BoundaryChannels>; COMB_LEN], FieldSolveFailures) {
    let (ctx, cache, st) = (&b.hero.ctx, &b.hero.cache, b.state);
    let crystal_at = |i: usize| {
        cache.biaxial_ch[i].map_or_else(
            || BoundaryCrystal::uniaxial(cache.n_o_ch[i], cache.n_e_ch[i], ctx.c_axis),
            BoundaryCrystal::biaxial,
        )
    };
    let incident = BoundaryIncident {
        direction: st.k,
        normal: b.normal,
        s_axis: b.plane_normal,
        inside: st.inside,
        second_mode: st.is_ext,
        carried_e: st
            .hero_mode
            .as_ref()
            .and_then(|mode| mode.state_for(st.k, st.is_ext))
            .map(|mode| mode.e_hat),
    };
    let hero = crystal_at(ctx.hero_idx);
    let solution = solve_crystal_boundary_checked(incident, hero);
    let mut failed = FieldSolveFailures::NONE;
    let solved = std::array::from_fn(|i| {
        let crystal = crystal_at(i);
        let response = if crystal.indices == hero.indices
            && crystal.axes == hero.axes
            && crystal.ordinary_extraordinary == hero.ordinary_extraordinary
        {
            solution
        } else {
            // The carried eigenfield belongs to the hero dielectric.
            solve_crystal_boundary_checked(
                BoundaryIncident {
                    carried_e: None,
                    ..incident
                },
                crystal,
            )
        };
        #[cfg(test)]
        let response = if crate::optics::raytracer::refraction::InjectedFieldSolveFailure::fails(i)
        {
            Err(BoundaryFailure::FieldSolve)
        } else {
            response
        };
        match response {
            Ok(_) => {}
            Err(BoundaryFailure::NonFiniteIncident) => failed.record_non_finite_incident(i),
            Err(BoundaryFailure::FieldSolve) => failed.record(i),
        }
        response.ok()
    });
    (solved, failed)
}

/// A coherent crystal pair and a single first mode share a slot but represent
/// different incident field spaces at the next boundary.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChannelTopology {
    Closed,
    Coherent,
    First,
    Second,
}

fn topology(response: &BoundaryChannels) -> [ChannelTopology; 3] {
    response.channels.map(|channel| {
        channel.map_or(ChannelTopology::Closed, |c| match c.field {
            None => ChannelTopology::Coherent,
            Some((_, false, _)) => ChannelTopology::First,
            Some((_, true, _)) => ChannelTopology::Second,
        })
    })
}

const fn event_kind(incident_inside: bool, slot: usize, air_open: bool) -> EventKind {
    match (incident_inside, slot, air_open) {
        (true, 0, _) | (false, 1 | 2, _) => EventKind::Transmit,
        (true, _, false) => EventKind::TotalReflect,
        _ => EventKind::Reflect,
    }
}

pub(super) fn expand_crystal(b: &BounceInput<'_, '_>) -> (Vec<Child>, f32, FieldSolveFailures) {
    let (response, failed) = responses(b);
    let Some(hero) = response[b.hero.ctx.hero_idx] else {
        return (Vec::new(), mean_intensity(&b.state.stokes), failed);
    };
    let hero_topology = topology(&hero);
    let diverged = response
        .iter()
        .any(|other| other.as_ref().map(topology) != Some(hero_topology));
    let order = if b.state.inside { [1, 2, 0] } else { [0, 1, 2] };
    let mut children = Vec::with_capacity(3);
    let mut dropped = response
        .iter()
        .zip(b.state.stokes)
        .filter_map(|(r, stokes)| r.is_none().then_some(stokes.intensity()))
        .sum::<f32>()
        / COMB_LEN as f32;
    for slot in order {
        let stokes = std::array::from_fn(|i| {
            response[i]
                .and_then(|r| r.channels[slot])
                .map_or(StokesVector::unpolarized(0.0), |c| {
                    c.stokes(b.state.stokes[i])
                })
        });
        if let Some(target) = hero.channels[slot] {
            let kind = event_kind(b.state.inside, slot, hero.channels[0].is_some());
            children.push(child(b.state, target, slot, stokes, kind, diverged));
        } else {
            dropped += mean_intensity(&stokes);
        }
    }
    (children, dropped, failed)
}

fn child(
    incident: PathState,
    target: BoundaryChannel,
    slot: usize,
    stokes: [StokesVector; COMB_LEN],
    kind: EventKind,
    diverged: bool,
) -> Child {
    Child {
        state: PathState {
            k: target.k,
            inside: slot != 0,
            is_ext: target
                .field
                .map_or(slot == 0 && incident.is_ext, |field| field.1),
            stokes,
            hero_mode: SolvedHeroMode::from_boundary(target.k, target),
        },
        s: target.s,
        kind,
        diverged,
    }
}
