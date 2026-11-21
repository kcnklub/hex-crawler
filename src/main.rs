mod game;
mod hex;

fn main() {
    let board = hex::Board::dungeon();
    println!("{} floor hexes", board.floor.len());
}
