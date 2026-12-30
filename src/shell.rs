pub fn init(key: &str) {
    let quoted = key.replace('\'', "'\\''");
    println!("typeset -g _cmdloom_key='{quoted}'");
    print!("{}", include_str!("../shell/cmdloom.zsh"));
}
