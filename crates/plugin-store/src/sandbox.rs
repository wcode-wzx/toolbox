//! A new fuel-metered instance per call. No WASI, host functions, DOM, or persistent memory.
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimitsBuilder};

const TEXT_LIMIT: usize = 256 * 1024;

pub fn execute(bytes: &[u8], input: Option<&str>) -> Result<String, String> {
    if input.is_some_and(|s| s.len() > TEXT_LIMIT) {
        return Err("输入超过 256 KiB".into());
    }
    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, bytes).map_err(|_| "无法解析 WebAssembly 模块")?;
    if module.imports().next().is_some() {
        return Err("插件不能导入外部接口".into());
    }
    let limits = StoreLimitsBuilder::new()
        .instances(1)
        .memories(1)
        .tables(1)
        .memory_size(16 * 1024 * 1024)
        .table_elements(4096)
        .build();
    let mut store = Store::new(&engine, limits);
    store.limiter(|limits| limits);
    store.set_fuel(10_000_000).map_err(|_| "无法设置执行预算")?;
    let instance = Linker::new(&engine)
        .instantiate_and_start(&mut store, &module)
        .map_err(|_| "模块初始化失败或超出资源上限")?;
    let memory = instance
        .get_memory(&store, "memory")
        .ok_or("缺少导出的 memory")?;
    let allocate = instance
        .get_typed_func::<i32, i32>(&store, "alloc")
        .map_err(|_| "alloc 接口无效")?;
    let transform = instance
        .get_typed_func::<(i32, i32), i64>(&store, "transform")
        .map_err(|_| "transform 接口无效")?;
    let Some(input) = input else {
        return Ok(String::new());
    };
    let len = input.len() as i32;
    let ptr = allocate
        .call(&mut store, len)
        .map_err(|_| "插件无法分配输入内存")?;
    memory
        .write(&mut store, ptr as usize, input.as_bytes())
        .map_err(|_| "输入地址无效")?;
    let result = transform
        .call(&mut store, (ptr, len))
        .map_err(|_| "插件运行失败或超出执行预算")? as u64;
    let size = (result >> 32) as usize;
    if size > TEXT_LIMIT {
        return Err("输出超过 256 KiB".into());
    }
    let mut output = vec![0; size];
    memory
        .read(&store, result as u32 as usize, &mut output)
        .map_err(|_| "输出地址无效")?;
    String::from_utf8(output).map_err(|_| "输出不是有效的 UTF-8 文本".into())
}
