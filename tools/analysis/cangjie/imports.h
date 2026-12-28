#pragma once
#include "cangjie/AST/Walker.h"
#include "cangjie/AST/Types.h"
#include "cangjie/Basic/Print.h"
#include <sstream>

// Called inside PrintFile after SEMA. No filesystem lookups or reconstructed
// target names. The caller and the exporting file each supply their own rows.
namespace Cangjie::TriAIImports {
using namespace AST;

inline void Emit(const File& file)
{
    std::ostringstream out;
    auto point = [&](const Position& p) {
        out << '[' << p.fileID << ',' << p.line << ',' << p.column << ']';
    };
    // A byte vector avoids treating source names or type renderings as JSON.
    auto text = [&](const std::string& value) {
        out << '[';
        bool first = true;
        for (unsigned char ch : value) {
            if (!first) {
                out << ',';
            }
            out << static_cast<unsigned>(ch);
            first = false;
        }
        out << ']';
    };
    auto publicFunction = [](const FuncDecl& f) {
        return f.TestAttr(Attribute::PUBLIC) && f.TestAttr(Attribute::GLOBAL)
            && !f.TestAttr(Attribute::COMPILER_ADD) && !f.TestAttr(Attribute::FOREIGN)
            && !f.curMacroCall && !f.outerDecl && !f.generic && !f.genericDecl && !f.ownerFunc
            && !f.doNotExport && !f.isReExportedOrRenamed && !f.hasVariableLenArg
            && (!f.funcBody || !f.funcBody->generic) && f.IsExportedDecl()
            && !f.fullPackageName.empty() && Ty::IsTyCorrect(f.ty);
    };
    auto identity = [&](const FuncDecl& f) {
        out << '[';
        text(f.fullPackageName);
        out << ',';
        text(f.identifier.Val());
        out << ',';
        text(f.ty->String());
        out << ']';
    };
    out << "\"triaiImports\":{\"format\":\"triai-cjc-imports/1\",\"exports\":[";
    bool first = true;
    for (const auto& node : file.decls) {
        if (!node || node->astKind != ASTKind::FUNC_DECL || node->curFile != &file
            || node->TestAttr(Attribute::IMPORTED)) {
            continue;
        }
        const auto& f = static_cast<const FuncDecl&>(*node);
        if (!publicFunction(f) || !file.curPackage || file.curPackage->accessible != AccessLevel::PUBLIC
            || file.curPackage->fullPackageName != f.fullPackageName || !f.funcBody || !f.funcBody->body) {
            continue;
        }
        if (!first) {
            out << ',';
        }
        first = false;
        out << '[';
        point(f.identifier.Begin());
        out << ',';
        identity(f);
        out << ']';
    }
    out << "],\"calls\":[";
    first = true;
    ConstWalker walker(&file, [&](Ptr<const Node> p) {
        if (p->curMacroCall || p->TestAttr(Attribute::COMPILER_ADD)) {
            return VisitAction::SKIP_CHILDREN;
        }
        if (p->astKind != ASTKind::CALL_EXPR || p->curFile != &file || !Ty::IsTyCorrect(p->ty)) {
            return VisitAction::WALK_CHILDREN;
        }
        const auto& call = static_cast<const CallExpr&>(*p);
        if (call.callKind != CallKind::CALL_DECLARED_FUNCTION || !call.resolvedFunction
            || !call.baseFunc || call.baseFunc->astKind != ASTKind::REF_EXPR
            || call.baseFunc->curFile != &file || call.baseFunc->curMacroCall
            || call.baseFunc->TestAttr(Attribute::COMPILER_ADD) || !Ty::IsTyCorrect(call.baseFunc->ty)) {
            return VisitAction::WALK_CHILDREN;
        }
        const auto& ref = static_cast<const RefExpr&>(*call.baseFunc);
        const auto& target = *call.resolvedFunction;
        if (!ref.ref.target || &*ref.ref.target != &target || !ref.ref.targets.empty()
            || !target.TestAttr(Attribute::IMPORTED) || !publicFunction(target)
            || !ref.instTys.empty() || !ref.typeArguments.empty()) {
            return VisitAction::WALK_CHILDREN;
        }
        if (!first) {
            out << ',';
        }
        first = false;
        out << '[';
        point(ref.ref.identifier.Begin());
        out << ',';
        point(ref.ref.identifier.End());
        out << ',';
        point(call.begin);
        out << ',';
        point(call.end);
        out << ',';
        identity(target);
        out << ']';
        return VisitAction::WALK_CHILDREN;
    });
    walker.Walk();
    out << "]},";
    PrintNoSplit(out.str());
}
} // namespace Cangjie::TriAIImports
