package atlas

// 同一份知识快照
func lookupAt(id: Int64): Int64 {
    return id
}

func resolve(id: Int64): Int64 {
    return lookupAt(id)
}
