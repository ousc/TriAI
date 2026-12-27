use super::{Error, Tool, Language, OUTPUT_LIMIT};
use std::{
    io::{Read,Write},
    process::{Command,Stdio},thread,time::{Duration,Instant},
};

impl Tool {
    pub(super) fn run(&self,language:Language,source:&[u8],authorized:&impl Fn()->bool)->Result<Vec<u8>,Error>{
        self.verify_executable()?;
        if !authorized(){return Err(Error::Unauthorized)}
        let mut command=Command::new(&self.executable);
        command.env_clear();
        #[cfg(windows)]
        for key in ["SystemRoot","windir"]{
            if let Some(value)=std::env::var_os(key){command.env(key,value);}
        }
        let mut child=command
            .current_dir(self.executable.parent().ok_or(Error::Integrity)?)
            .arg("--parse").arg(match language{Language::Cangjie=>"cangjie",Language::ArkTs=>"arkts"})
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn().map_err(|_|Error::Execution)?;
        let mut input=child.stdin.take().ok_or(Error::Execution)?;
        let output=child.stdout.take().ok_or(Error::Execution)?;
        thread::scope(|scope|{
            let writer=scope.spawn(move ||input.write_all(source));
            let reader=scope.spawn(move ||{
                let mut data=vec![];
                output.take(OUTPUT_LIMIT as u64+1).read_to_end(&mut data)?;
                Ok::<_,std::io::Error>(data)
            });
            let start=Instant::now();
            let status=loop{
                let error=if !authorized(){Error::Unauthorized}
                    else if start.elapsed()>Duration::from_secs(60){Error::Timeout}
                    else{match child.try_wait(){
                        Ok(Some(status))=>break status,
                        Ok(None)=>{thread::sleep(Duration::from_millis(5));continue},
                        Err(_)=>Error::Execution,
                    }};
                let _=child.kill();
                let _=child.wait();
                return Err(error)
            };
            let data=reader.join().map_err(|_|Error::Execution)?.map_err(|_|Error::Execution)?;
            if data.len()>OUTPUT_LIMIT{return Err(Error::TooLarge)}
            writer.join().map_err(|_|Error::Execution)?.map_err(|_|Error::Execution)?;
            if !status.success(){return Err(Error::Execution)}
            Ok(data)
        })
    }
}
