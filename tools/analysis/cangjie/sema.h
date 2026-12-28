#pragma once
#include "cangjie/AST/Walker.h"
#include "cangjie/AST/Types.h"
#include "cangjie/Basic/Print.h"
#include <sstream>

// Compile into the approved frontend's PrintSymbolTable.cpp. The only
// producer is the post-SEMA walk of the file already being printed.
namespace Cangjie::TriAISema {
using namespace AST;

inline void Emit(const File& file)
{
    std::ostringstream out;
    out << "\"triaiSema\":{\"format\":\"triai-cjc-sema/1\",\"nodes\":[";
    bool first = true;
    auto start = [&](unsigned tag) {
        if (!first) {
            out << ',';
        }
        first = false;
        out << '[' << tag;
    };
    auto point = [&](const Position& pos) {
        out << ",[" << pos.fileID << ',' << pos.line << ',' << pos.column << ']';
    };
    auto local = [&](const Node& n) {
        return n.curFile && &*n.curFile == &file && !n.curMacroCall && !n.TestAttr(Attribute::COMPILER_ADD)
            && n.begin.fileID == n.end.fileID
            && Ty::IsTyCorrect(n.ty);
    };
    ConstWalker walker(&file, [&](Ptr<const Node> p) {
        const Node& n = *p;
        if (n.curMacroCall || n.TestAttr(Attribute::COMPILER_ADD)) {
            return VisitAction::SKIP_CHILDREN;
        }
        if (!local(n)) {
            return VisitAction::WALK_CHILDREN;
        }
        // The result of a signature is the explicit result annotation;
        // never substitute the compiler's entire function type for it.
        auto annotation = [&](const Decl& subject, const Type& type) {
            if (!local(type) || !type.ty->typeArgs.empty()) {
                return;
            }
            if (type.astKind == ASTKind::PRIMITIVE_TYPE && type.ty->IsPrimitive() &&
                static_cast<const PrimitiveType&>(type).kind == type.ty->kind) {
                start(7);
                point(type.begin);
                point(type.end);
                point(subject.identifier.Begin());
                out << ',' << static_cast<unsigned>(type.ty->kind) << ']';
            } else if (type.astKind == ASTKind::REF_TYPE) {
                const auto& ref = static_cast<const RefType&>(type);
                const auto target = ref.ref.target;
                if (target && local(*target) && ref.ref.targets.empty() && ref.typeArguments.empty() &&
                    target->ty == type.ty && (target->astKind == ASTKind::GENERIC_PARAM_DECL ||
                        Ty::GetDeclPtrOfTy(type.ty) == target)) {
                    start(6);
                    point(type.begin);
                    point(type.end);
                    point(subject.identifier.Begin());
                    point(target->identifier.Begin());
                    out << ']';
                }
            }
        };
        if (n.astKind == ASTKind::VAR_DECL || n.astKind == ASTKind::FUNC_PARAM ||
            n.astKind == ASTKind::PROP_DECL) {
            const auto& var = static_cast<const VarDecl&>(n);
            if (var.type && var.ty == var.type->ty) {
                annotation(var, *var.type);
            }
        } else if (n.astKind == ASTKind::FUNC_DECL) {
            const auto& fn = static_cast<const FuncDecl&>(n);
            if (fn.funcBody && fn.funcBody->retType) {
                annotation(fn, *fn.funcBody->retType);
            }
        } else if (n.astKind == ASTKind::CLASS_DECL || n.astKind == ASTKind::INTERFACE_DECL ||
                   n.astKind == ASTKind::STRUCT_DECL || n.astKind == ASTKind::ENUM_DECL) {
            const auto& owner = static_cast<const InheritableDecl&>(n);
            auto generic = owner.GetGeneric();
            std::vector<Position> params;
            if (generic) {
                for (const auto& param : generic->typeParameters) {
                    if (!param || !local(*param) || params.size() == 64) {
                        return VisitAction::WALK_CHILDREN;
                    }
                    params.push_back(param->identifier.Begin());
                }
            }
            start(4);
            point(owner.identifier.Begin());
            for (const auto& param : params) {
                point(param);
            }
            out << ',' << (owner.TestAttr(Attribute::SEALED) ? 1 : 0) << ']';
            for (const auto& base : owner.inheritedTypes) {
                if (!base || base->astKind != ASTKind::REF_TYPE || !local(*base)) {
                    continue;
                }
                const auto& head = static_cast<const RefType&>(*base);
                auto target = head.ref.target;
                if (!target || !local(*target) || !head.ref.targets.empty() ||
                    !head.typeArguments.empty() || !head.ty->typeArgs.empty() ||
                    Ty::GetDeclPtrOfTy(head.ty) != target) {
                    continue;
                }
                start(5);
                point(head.begin);
                point(head.end);
                point(owner.identifier.Begin());
                point(target->identifier.Begin());
                out << ']';
            }
        }
        if (n.astKind == ASTKind::PRIMITIVE_TYPE || n.astKind == ASTKind::LIT_CONST_EXPR) {
            const bool primitive = n.astKind == ASTKind::PRIMITIVE_TYPE;
            if (!n.ty->IsPrimitive() || (!primitive && static_cast<const LitConstExpr&>(n).siExpr)
                || (primitive && static_cast<const PrimitiveType&>(n).kind != n.ty->kind)) {
                return VisitAction::WALK_CHILDREN;
            }
            start(primitive ? 1 : 2);
            point(n.begin);
            point(n.end);
            out << ',' << static_cast<unsigned>(n.ty->kind) << ']';
        }
        if (n.astKind != ASTKind::MEMBER_ACCESS) {
            return VisitAction::WALK_CHILDREN;
        }
        const auto& member = static_cast<const MemberAccess&>(n);
        if (!member.target || !member.targets.empty() || !local(*member.target)
            || !member.baseExpr || member.baseExpr->astKind != ASTKind::REF_EXPR
            || !local(*member.baseExpr) || member.isExposedAccess || member.isPattern) {
            return VisitAction::WALK_CHILDREN;
        }
        const auto& base = static_cast<const RefExpr&>(*member.baseExpr);
        auto decl = base.ref.target;
        auto owner = Ty::GetDeclPtrOfTy(base.ty);
        if (!decl || !base.ref.targets.empty() || !local(*decl) || decl->ty != base.ty
            || !owner || !local(*owner) || base.ty->typeArgs.size() > 64
            || (decl->astKind != ASTKind::VAR_DECL && decl->astKind != ASTKind::FUNC_PARAM)) {
            return VisitAction::WALK_CHILDREN;
        }
        const auto& var = static_cast<const VarDecl&>(*decl);
        if (!var.type || !local(*var.type) || var.type->ty != base.ty) {
            return VisitAction::WALK_CHILDREN;
        }
        auto generic = owner->GetGeneric();
        if ((generic ? generic->typeParameters.size() : 0) != base.ty->typeArgs.size()) {
            return VisitAction::WALK_CHILDREN;
        }
        std::vector<Position> args;
        for (auto ty : base.ty->typeArgs) {
            if (!Ty::IsTyCorrect(ty) || !ty->typeArgs.empty() ||
                (ty->kind != TypeKind::TYPE_CLASS && ty->kind != TypeKind::TYPE_STRUCT &&
                    ty->kind != TypeKind::TYPE_ENUM && ty->kind != TypeKind::TYPE_INTERFACE)) {
                return VisitAction::WALK_CHILDREN;
            }
            const auto& formal = generic->typeParameters[args.size() / 2];
            auto typeDecl = Ty::GetDeclPtrOfTy(ty);
            if (!formal || !local(*formal) || !typeDecl || !local(*typeDecl)) {
                return VisitAction::WALK_CHILDREN;
            }
            args.push_back(formal->identifier.Begin());
            args.push_back(typeDecl->identifier.Begin());
        }
        start(3);
        point(n.begin);
        point(n.end);
        point(member.field.Begin());
        point(member.target->identifier.Begin());
        point(base.ref.identifier.Begin());
        point(decl->identifier.Begin());
        point(owner->identifier.Begin());
        point(var.type->begin);
        point(var.type->end);
        for (const auto& arg : args) {
            point(arg);
        }
        out << ']';
        return VisitAction::WALK_CHILDREN;
    });
    walker.Walk();
    out << "]},";
    PrintNoSplit(out.str());
}
} // namespace Cangjie::TriAISema
