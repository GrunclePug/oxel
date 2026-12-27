//! Generate a small island and sample its terrain without starting a client.
use oxel_landscape::{Recipe, TerrainError, World};

fn main() -> Result<(), TerrainError> {
    let recipe = Recipe::parse(include_str!("../crates/oxel-landscape/recipes/small.ron"))?;
    let world = World::try_generate(&recipe, 1)?;
    println!("Seed {} · {} × {} cells", recipe.seed, world.nx, world.nz);
    for (x, z) in [(0.0, 0.0), (750.0, 750.0), (-500.0, 600.0)] {
        if let Some(i) = world.cell_at(x, z) {
            println!("({x}, {z})  {:.1} m  {:?}", world.height[i], world.biome[i]);
        }
    }
    Ok(())
}
