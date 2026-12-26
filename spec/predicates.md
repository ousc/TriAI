# 辅助谓词与递归

[系统规范](README.md) · [关系目录](relations.md)

所有规则在同一有限活动域解释。普通谓词按下列定义展开。特殊谓词以链接中的 Lean 定义为准。路径递归以边为起点，是否包含零步由各自规则明确给出。类型赋值、配对调用和规则饱和分别采用有限约束求解、匹配的进入退出和正向推理。

### depEdge

仅跨可见依赖边。

```text
depEdge w x y ⇔ ex(rev,R02(w,x,y,rev) and exposed(x,y))
```

### depPath

可见依赖路径

[depPath w x y](../lean/model/depPath.inc) 读取 `depEdge`。

### scopePath

可见作用域路径

[scopePath t x y](../lean/model/scopePath.inc) 读取 `R08`。

### rawName

按名字空间和可见性连接。

```text
rawName t ref decl ⇔ ex(s,d,n,ns,R07(t,s,ref) and lexical(ref,s,1) and R07(t,d,decl) and lexical(decl,d,0) and spelling(ref,n,ns) and spelling(decl,n,ns) and (s==d or scopePath(t,s,d)) and (s==d or exported(decl)))
```

### nearer

用查找图的严格先后关系计算遮蔽。环中互达者并列。

```text
nearer t ref near far ⇔ ex(origin,a,b,lexical(ref,origin,1) and lexical(near,a,0) and lexical(far,b,0) and not a==b and (origin==a or scopePath(t,origin,a)) and scopePath(t,a,b) and not scopePath(t,b,a))
```

### viable

按位置精确类型匹配，允许不带参数约束的普通引用。

```text
viable t ref decl ⇔ R09(t,ref,decl) and not ex(i,typ,expects(ref,i,typ) and not parameterType(decl,i,typ)) and (not ex(n,callArity(ref,n)) or ex(n,callArity(ref,n) and formalArity(decl,n)))
```

### typed

有限枚举满足类型注记、同型约束和上下文约束的赋值

[typed t expr typ](../lean/model/typed.inc) 读取 `R13`。

### inherits

投影继承头。

```text
inherits t x y ⇔ ex(subst,R15(t,x,y,subst))
```

### ancestorPath

继承路径

[ancestorPath t x y](../lean/model/ancestorPath.inc) 读取 `inherits`。

### methodAt

从成员与方法签名槽定位具体实现。

```text
methodAt t owner key impl ⇔ R12(t,owner,impl) and slotKey(impl,key) and concrete(impl)
```

### dispatch

从接收者及祖先选择没有更近覆盖的实现。前提是合法无环继承图。

```text
dispatch t receiver key impl ⇔ ex(owner,(owner==receiver or ancestorPath(t,receiver,owner)) and methodAt(t,owner,key,impl) and not ex(mid,other,(mid==receiver or ancestorPath(t,receiver,mid)) and ancestorPath(t,mid,owner) and methodAt(t,mid,key,other)))
```

### callEdge

在同一调用点连接所属函数和派发。

```text
callEdge t x y ⇔ ex(site,R14(t,x,site) and R18(t,site,y))
```

### callPath

非空调用路径

[callPath t x y](../lean/model/callPath.inc) 读取 `callEdge`。

### avoid

删除指定结点的控制流。

```text
avoid t stop x y ⇔ R22(t,x,y) and not x==stop and not y==stop
```

### avoidPath

避开目标的路径

[avoidPath t stop x y](../lean/model/avoidPath.inc) 读取 `avoid`。

### controlPath

控制流路径

[controlPath t x y](../lean/model/controlPath.inc) 读取 `R22`。

### postDom

仅针对到唯一出口的有限路径，排除根本到不了出口的结点。

```text
postDom t x y ⇔ ex(exitId,exitOf(t,exitId) and (x==exitId or controlPath(t,x,exitId)) and (x==y or (not x==exitId and not avoidPath(t,y,x,exitId))))
```

### copies

赋值传播边从值来源指向接收变量。

```text
copies t x y ⇔ ex(op,k,R20(t,op,k) and assignVar(op,x,y))
```

### copyPath

拷贝链

[copyPath t x y](../lean/model/copyPath.inc) 读取 `copies`。

### kills

仅唯一且无条件覆盖同一具体位置才强杀。

```text
kills t node obj field ⇔ R24(t,node,1,obj,field) and singletonObject(obj) and unconditional(node) and not ex(o,R24(t,node,1,o,field) and not o==obj)
```

### liveStep

从源节点离开前检查覆盖。

```text
liveStep t obj field x y ⇔ R22(t,x,y) and not kills(t,x,obj,field)
```

### livePath

不越过覆盖点。

[livePath t obj field x y](../lean/model/livePath.inc) 读取 `liveStep`。

### localFlow

控制、到达定义与局部表达式操作数。

```text
localFlow t x y ⇔ R23(t,x,y) or ex(o,f,R25(t,x,y,o,f)) or ex(role,R20(t,y,role) and operandAt(y,x) and pureRole(role))
```

### enterCall

按调用点进入形参。

```text
enterCall t site x y ⇔ ex(method,R26(t,site,x,method,y))
```

### leaveCall

从被调输出回到对应调用点。

```text
leaveCall t site x y ⇔ ex(method,R18(t,site,method) and outputOf(method,x) and returnSlot(site,y))
```

### balanced

配对闭包

[balanced t x y](../lean/model/balanced.inc) 读取 `localFlow enterCall leaveCall`。

### visibleAt

半开双时间窗口。

```text
visibleAt ev valid known ⇔ ex(lo,hi,arrived,withdrawn,envelope(ev,lo,hi,arrived,withdrawn) and lo<=valid and valid<hi and arrived<=known and known<withdrawn)
```

### supports

极性与上下文必须来自同一证据。

```text
supports snap claim sign ⇔ ex(ev,ctx,R42(snap,ev,claim,sign) and scopeOf(ev,ctx) and enabledIn(snap,ctx))
```

### proved

正向规则饱和

[proved snap claim](../lean/model/proved.inc) 读取 `supports`。

### certificate

解释存在性

[certificate snap claim](../lean/model/certificate.inc) 读取 `proved`。

### samePart

规范化签名、函数体和上下文分别按内容等价比较。

```text
samePart leftId rightId part ⇔ ex(content,feature(leftId,part,content) and feature(rightId,part,content))
```

### partValue

特征相等计 1，否则 0。布尔常量 0 和 1 均属于活动域。

```text
partValue leftId rightId part value ⇔ (value==1 and samePart(leftId,rightId,part)) or (value==0 and not samePart(leftId,rightId,part))
```

### diffKey

对基础键值及规则版本取对称差。

```text
diffKey change key ⇔ ex(old,new,R48(change,old,new) and ex(v,(attributeAt(old,key,v) and not attributeAt(new,key,v)) or (attributeAt(new,key,v) and not attributeAt(old,key,v))))
```

### moveVote

在旧调用点与拆分后的具体目标之间加入带来源的迁移意见。

```text
moveVote change use dest sign ⇔ ex(old,new,decl,ev,v,k,R48(change,old,new) and R11(old,decl,use) and R49(change,decl,dest,1) and asOf(new,v,k) and visibleAt(ev,v,k) and migrationAdvice(ev,change,use,dest,sign))
```

### chooseMove

唯一目标可以直接延续；多个目标必须有无冲突的逐调用点意见。

```text
chooseMove change decl use dest ⇔ R49(change,decl,dest,1) and not R49(change,decl,dest,0) and not R84(change,use) and (R83(change,use,dest) or (not ex(other,R49(change,decl,other,1) and not other==dest) and not moveVote(change,use,dest,0)))
```

### docYes

在声明的半开版本范围内。

```text
docYes doc snap ⇔ ex(v,lo,hi,releaseNo(snap,v) and docRange(doc,lo,hi) and lo<=v and v<hi)
```

### reasonAttestation

限定到同一条证据的来源、决策、选项、版本作用域与窗口。

```text
reasonAttestation snap decision choice reason ev sign ⇔ ex(valid,known,scope,asOf(snap,valid,known) and visibleAt(ev,valid,known) and scopeOf(ev,scope) and enabledIn(snap,scope) and reasonStatement(ev,decision,choice,reason,sign))
```

### causalEdge

阶段 0 发送、1 消费、2 效应。要求相同运行、可靠关联与封闭的联合父集。

```text
causalEdge runId parent child ⇔ ex(a,b,i,j,g,r,eventRow(runId,parent,a,i,0) and eventRow(runId,child,b,j,1) and parentInput(child,g,r,parent) and R66(child,g) and correlation(runId,parent,child,r)) or ex(a,b,i,j,g,r,eventRow(runId,parent,a,i,1) and eventRow(runId,child,b,j,2) and parentInput(child,g,r,parent) and R66(child,g) and correlation(runId,parent,child,r))
```

### causalPath

证据路径

[causalPath runId x y](../lean/model/causalPath.inc) 读取 `causalEdge`。
