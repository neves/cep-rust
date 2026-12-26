// Compare two release binaries sequentially with identical HTTP queries.
import assert from "node:assert/strict";
const binaries = Bun.argv.slice(2);
if (binaries.length !== 2) throw Error("bench_queries.ts <baseline> <candidate>");
const port = 18162;
const expected = new Map<string,string>();
const cases = [
  { name:"prefix", paths:["01001","58446","87010","999","040","301","880","700"].map(p=>"/cep?prefix="+p+"&limit=10"), rounds:10, clients:1 },
  { name:"search", paths:["Paulista","Praça da Sé","Galante","Avenida Brasil","zzzzinexistente"].map(q=>"/search?q="+encodeURIComponent(q)+"&limit=5"), rounds:4, clients:1 },
  { name:"http", paths:["01001001","58446970","40344725","01008907","01001000","87010000","75320001","38540000"].map(c=>"/cep/"+c), rounds:128, clients:4 },
];
async function run(bin:string) {
  const proc=Bun.spawn([bin,"--serve","--host","127.0.0.1","--port",String(port),"--workers","4"],{stdout:"ignore",stderr:"ignore"});
  const url="http://127.0.0.1:"+port;
  try {
    for(let i=0;i<100;i++){
      if(proc.exitCode!==null)throw Error("server exited");
      try{const r=await fetch(url+"/health");await r.text();if(r.ok)break}catch{}
      await Bun.sleep(30);
    }
    for(const {name,paths,rounds,clients} of cases){
      const times:number[]=[];
      async function query(path:string,record:boolean){
        const start=Bun.nanoseconds();
        const response=await fetch(url+path);
        const body=await response.text();
        if(record)times.push((Bun.nanoseconds()-start)/1e6);
        assert.equal(response.status,200,path);
        if(!expected.has(path)) expected.set(path,body);
        assert(body===expected.get(path),path);
      }
      for(const path of paths)await query(path,false);
      const start=Bun.nanoseconds();
      await Promise.all(Array.from({length:clients},async(_,worker)=>{
        for(let i=0;i<rounds*paths.length;i++)await query(paths[(i+worker)%paths.length]!,true);
      }));
      const elapsed=(Bun.nanoseconds()-start)/1e9;
      times.sort((a,b)=>a-b);
      console.log(bin,name,times.length,...[.5,.95].map(p=>times[Math.ceil(times.length*p)-1]!.toFixed(3)),(times.length/elapsed).toFixed(1));
    }
  } finally {proc.kill();await proc.exited}
}
for(const binary of [...binaries,...binaries.slice().reverse()]) await run(binary);
