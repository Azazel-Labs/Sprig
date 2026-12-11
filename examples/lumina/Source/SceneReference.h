// CPU reference for the host triangle, used by -selftest to check hard edges and configurable AA.
#pragma once
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <vector>

namespace SceneReference
{
    struct Point { float x, y; };
    inline Point Sub(Point a, Point b) { return { a.x-b.x, a.y-b.y }; }
    inline float Cross(Point a, Point b) { return a.x*b.y-a.y*b.x; }
    inline float Length(Point a) { return std::sqrt(a.x*a.x+a.y*a.y); }

    inline bool Check(const uint8_t* pixels, uint32_t width, uint32_t height, float time, float aa, uint8_t* reference = nullptr)
    {
        Point p[3];
        for (int i=0;i<3;++i)
        {
            const float angle=time+float(i)*2.0943951f;
            p[i]={ (std::sin(angle)*0.75f*float(height)/float(width)+1.0f)*0.5f*width,
                   (-std::cos(angle)*0.75f+1.0f)*0.5f*height };
        }
        const float area=Cross(Sub(p[1],p[0]),Sub(p[2],p[0]));
        const float lengths[3]={Length(Sub(p[2],p[1])),Length(Sub(p[0],p[2])),Length(Sub(p[1],p[0]))};
        const float colors[3][3]={{1.0f,0.25f,0.3f},{0.3f,1.0f,0.45f},{0.3f,0.45f,1.0f}};
        const float top[3]={0.05f,0.08f,0.14f}, bottom[3]={0.16f,0.05f,0.20f};
        uint32_t off=0, fringe=0;
        unsigned worst=0;
        for (uint32_t y=0;y<height;++y) for (uint32_t x=0;x<width;++x)
        {
            const Point at={float(x)+0.5f,float(y)+0.5f};
            float bary[3]={Cross(Sub(p[1],at),Sub(p[2],at))/area,
                           Cross(Sub(p[2],at),Sub(p[0],at))/area,
                           Cross(Sub(p[0],at),Sub(p[1],at))/area};
            const float distance=std::min(bary[0]*std::abs(area)/lengths[0],
                std::min(bary[1]*std::abs(area)/lengths[1],bary[2]*std::abs(area)/lengths[2]));
            const float coverage=aa>0 ? std::clamp(distance/aa+0.5f,0.0f,1.0f) : (distance>=0 ? 1.0f : 0.0f);
            fringe+=coverage>0 && coverage<1;
            float total=0;
            for (float& b : bary) { b=std::max(b,0.0f); total+=b; }
            unsigned pixelWorst=0, alternateWorst=0;
            for (int c=0;c<3;++c)
            {
                const float color=(bary[0]*colors[0][c]+bary[1]*colors[1][c]+bary[2]*colors[2][c])/total;
                // The backdrop is stored in an 8-bit target before the triangle blends over it.
                const float background=std::round((top[c]+(bottom[c]-top[c])*(float(y)+0.5f)/height)*255.0f)/255.0f;
                const int expected=int(std::round((color*coverage+background*(1.0f-coverage))*255.0f));
                if (reference) reference[(y*width+x)*4+c]=uint8_t(expected);
                const unsigned delta=pixels ? unsigned(std::abs(int(pixels[(y*width+x)*4+c])-expected)) : 0;
                pixelWorst=std::max(pixelWorst,delta);
                const int alternate=int(std::round((color*(1.0f-coverage)+background*coverage)*255.0f));
                if (pixels) alternateWorst=std::max(alternateWorst,unsigned(std::abs(int(pixels[(y*width+x)*4+c])-alternate)));
            }
            // Rasterizer edge equations are quantized. Within one 1/256-pixel subpixel step a hard edge may
            // choose either side; it must still produce a full triangle or backdrop color, never a partial mix.
            if (aa<=0 && std::abs(distance)<1.0f/256.0f) pixelWorst=std::min(pixelWorst,alternateWorst);
            worst=std::max(worst,pixelWorst);
            if (reference) reference[(y*width+x)*4+3]=255;
            const bool bad=pixels && (pixelWorst>2 || pixels[(y*width+x)*4+3]!=255);
            off+=bad;
        }
        if (!pixels) return true;
        const bool passed=off==0 && (aa<=0 || fringe>0);
        std::printf("Triangle AA %.2f px: %u fringe pixels, max difference %u, %u outside tolerance: %s\n",
            aa,fringe,worst,off,passed ? "match" : "DIFFER");
        return passed;
    }

    inline std::vector<uint8_t> Render(uint32_t width, uint32_t height, float time, float aa)
    {
        std::vector<uint8_t> pixels(size_t(width)*height*4);
        Check(nullptr,width,height,time,aa,pixels.data());
        return pixels;
    }
}
