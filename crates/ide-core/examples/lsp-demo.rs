// Demo file for checking LSP formatting (Ctrl+Alt+L) and quick fixes (Ctrl+.).
// The formatting is deliberately ugly, and the code has fixable problems:
// a missing import, an unused variable, and a comparison with `true`.

fn main() {
    let counts: HashMap<String, u32> = HashMap::new();
    let mut total = 0;
    let _unused_value = 42;
    let ready = true;
    if ready == true {
        total += 1;
    }
    if ready == false {
        total += 2;
    }
    for _ in 0..3 {
        total += 1;
    }
    let greeting = format!("total is {}", total);
    println!("{}",greeting);
    println!("done");
    let _ = counts;
}

fn helper(x:i32)->i32{
    if x>10 {return x*2;}
    x+1
}
